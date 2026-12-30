use std::io::{self, BufRead, BufReader, Read as _};
use std::sync::Arc;
use std::time::Instant;

use ssx_ridernet_proto::batch::{self, MAX_RECORD_HEAD, Record};
use ssx_ridernet_proto::error::{ErrorAnswer, MAX_ERROR_BODY};
use ssx_ridernet_proto::{ErrorCode, Refusal};

use crate::client::{Answer, Exchange, Failure, Job, Kept, Shared, judge, lost, post_batch, session};
use crate::https;
use crate::token::AccessToken;

type Refused = (Arc<dyn Job>, Failure);

enum Ended {
    Answered(Vec<Refused>),
    Unknown,
}

pub(crate) fn serve(shared: &Shared, jobs: Vec<Arc<dyn Job>>, kept: &mut Option<Kept>) -> Vec<Arc<dyn Job>> {
    let now = Instant::now();
    let until = jobs.iter().map(|job| job.send(now)).max().unwrap_or(now);
    let token = match session(shared, until) {
        Ok(token) => token,
        Err(failure) => {
            end_all(shared, &jobs, &failure);
            return Vec::new();
        }
    };
    let refused = match exchange(shared, &jobs, &token, until, kept) {
        Ended::Answered(refused) => refused,
        Ended::Unknown => return jobs,
    };
    drop(token);
    if refused.is_empty() {
        return Vec::new();
    }
    let again: Vec<Arc<dyn Job>> = refused.into_iter().map(|(job, _)| job).collect();
    match crate::client::access_token(shared, true, until) {
        Ok(fresh) => {
            if let Ended::Answered(refused) = exchange(shared, &again, &fresh, until, kept) {
                for (job, failure) in refused {
                    end(shared, &*job, Err(failure), None);
                }
            } else {
                let gone = Failure::Unreachable("the service no longer takes batches".into());
                end_all(shared, &again, &gone);
            }
        }
        Err(failure) => end_all(shared, &again, &failure),
    }
    Vec::new()
}

fn end(shared: &Shared, job: &dyn Job, outcome: Result<Vec<u8>, Failure>, pushed: Option<Vec<u8>>) {
    let after = shared.arrived(pushed);
    job.finish(outcome, after);
    job.disarm();
}

fn end_all(shared: &Shared, jobs: &[Arc<dyn Job>], failure: &Failure) {
    for job in jobs {
        end(shared, &**job, Err(failure.clone()), None);
    }
}

fn exchange(
    shared: &Shared,
    jobs: &[Arc<dyn Job>],
    token: &AccessToken,
    until: Instant,
    kept: &mut Option<Kept>,
) -> Ended {
    let left = until.saturating_duration_since(Instant::now());
    if left.is_zero() {
        end_all(shared, jobs, &Failure::TimedOut);
        return Ended::Answered(Vec::new());
    }
    let exchange = Exchange::kept(shared, kept);
    let jobs: Vec<Arc<dyn Job>> = jobs.iter().filter(|job| job.arm(&exchange)).cloned().collect();
    if !exchange.begin() {
        return Ended::Answered(Vec::new());
    }
    let mut body = Vec::new();
    for job in &jobs {
        let spec = job.spec();
        let command = spec.body.as_ref().map_or(&[][..], |(body, _)| body);
        batch::write_entry(&mut body, &spec.path, spec.frame.as_deref(), command);
    }
    let mut response = match post_batch(shared, &exchange, &body, token, left) {
        Ok(response) => response,
        Err(e) => {
            *kept = None;
            end_all(shared, &jobs, &lost(shared, &exchange, e));
            return Ended::Answered(Vec::new());
        }
    };
    if response.status().as_u16() == 200 {
        let mut stream = BufReader::new(response.body_mut().as_reader());
        let read = records(shared, &exchange, &jobs, &mut stream);
        if !read.whole {
            *kept = None;
        }
        return Ended::Answered(read.refused);
    }
    whole(shared, &jobs, &mut response, kept)
}

fn whole(
    shared: &Shared,
    jobs: &[Arc<dyn Job>],
    response: &mut ureq::http::Response<ureq::Body>,
    kept: &mut Option<Kept>,
) -> Ended {
    let (status, retry_after) = (response.status().as_u16(), https::retry_after(response));
    let body = https::read_body(response, MAX_ERROR_BODY).unwrap_or_else(|_| {
        *kept = None;
        Vec::new()
    });
    let unknown = ErrorAnswer::from_json(&body).is_ok_and(|said| said.code == ErrorCode::Refused(Refusal::NotFound));
    let failure = match judge(shared, Answer::new(status, retry_after, body)) {
        Ok(_) => Failure::Malformed(format!("HTTP {status} to a batch")),
        Err(failure) => failure,
    };
    if status == 404 && unknown {
        for job in jobs {
            job.disarm();
            job.unsend();
        }
        return Ended::Unknown;
    }
    if status == 401 {
        return Ended::Answered(jobs.iter().map(|job| (put_off(job), failure.clone())).collect());
    }
    end_all(shared, jobs, &failure);
    Ended::Answered(Vec::new())
}

fn put_off(job: &Arc<dyn Job>) -> Arc<dyn Job> {
    job.disarm();
    Arc::clone(job)
}

struct Read {
    refused: Vec<Refused>,
    whole: bool,
}

enum Broken {
    Lost(io::Error),
    Malformed(&'static str),
}

const SHORT: Broken = Broken::Malformed("its end before its last record");

impl From<io::Error> for Broken {
    fn from(e: io::Error) -> Self {
        Self::Lost(e)
    }
}

fn records(shared: &Shared, exchange: &Exchange, jobs: &[Arc<dyn Job>], stream: &mut impl BufRead) -> Read {
    let mut refused = Vec::new();
    for (at, job) in jobs.iter().enumerate() {
        if !exchange.wanted() {
            return Read { refused, whole: false };
        }
        let answer = match record(stream, &**job) {
            Ok(answer) => answer,
            Err(broken) => {
                let failure = match broken {
                    Broken::Lost(e) => lost(shared, exchange, e.into()),
                    Broken::Malformed(why) => {
                        shared.link().reached();
                        Failure::Malformed(format!("a batch's answer: {why}"))
                    }
                };
                end_all(shared, &jobs[at..], &failure);
                return Read { refused, whole: false };
            }
        };
        let (status, pushed) = (answer.status, answer.pushed);
        let outcome = judge(shared, Answer { pushed: None, ..answer });
        match outcome {
            Err(failure) if status == 401 => {
                shared.arrived(pushed);
                refused.push((put_off(job), failure));
            }
            outcome => end(shared, &**job, outcome, pushed),
        }
    }
    Read { refused, whole: matches!(stream.fill_buf(), Ok([])) }
}

fn record(stream: &mut impl BufRead, job: &dyn Job) -> Result<Answer, Broken> {
    let mut line = Vec::new();
    stream.by_ref().take(MAX_RECORD_HEAD as u64).read_until(b'\n', &mut line)?;
    if line.pop() != Some(b'\n') {
        return Err(if line.len() + 1 < MAX_RECORD_HEAD {
            SHORT
        } else {
            Broken::Malformed("a record's head without an end")
        });
    }
    let head = Record::parse(&line).ok_or(Broken::Malformed("a record's head that does not read"))?;
    let mut answer = Answer::new(head.status, head.retry_after, Vec::new());
    if head.pushed > 0 {
        let part = bytes(stream, head.pushed)?;
        if job.spec().frame.is_some() {
            answer.pushed = Some(part);
        } else {
            answer.framing = Some("a pushed part on the answer of a request that named no frame".to_owned());
        }
    }
    let taken = (200..300).contains(&head.status);
    if head.body > if taken { job.spec().max_answer } else { MAX_ERROR_BODY } {
        answer.too_large = taken;
        if io::copy(&mut stream.by_ref().take(head.body as u64), &mut io::sink())? < head.body as u64 {
            return Err(SHORT);
        }
    } else {
        answer.body = bytes(stream, head.body)?;
    }
    Ok(answer)
}

fn bytes(stream: &mut impl BufRead, n: usize) -> Result<Vec<u8>, Broken> {
    let mut bytes = Vec::new();
    stream.by_ref().take(n as u64).read_to_end(&mut bytes)?;
    if bytes.len() < n { Err(SHORT) } else { Ok(bytes) }
}

#[cfg(test)]
mod tests;
