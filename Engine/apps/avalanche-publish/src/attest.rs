use std::collections::BTreeMap;

use anyhow::{Context as _, Result, ensure};
use serde_json::Value;
use ssx_update::types::{Hash, Platform};

use crate::record::Listed;

const ISSUER: &str = "https://token.actions.githubusercontent.com";
const PREDICATE: &str = "https://slsa.dev/provenance/v1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attested {
    pub commit: String,
    pub files: BTreeMap<String, Hash>,
}

impl Attested {
    pub fn read(outputs: &[Vec<u8>], source: &str) -> Result<Self> {
        let mut commits = Vec::new();
        let mut files = BTreeMap::new();
        for output in outputs {
            let all: Value = serde_json::from_slice(output).context("no JSON of gh attestation verify")?;
            let all = all.as_array().context("no list of attestations")?;
            ensure!(!all.is_empty(), "no attestation");
            for attestation in all {
                let result = &attestation["verificationResult"];
                let certificate = &result["signature"]["certificate"];
                let text = |name: &str| certificate[name].as_str().with_context(|| format!("no {name}"));
                ensure!(text("issuer")? == ISSUER, "attested by {}", text("issuer")?);
                ensure!(text("sourceRepositoryURI")? == source, "built from {}", text("sourceRepositoryURI")?);
                let signer = text("buildSignerURI")?;
                let own = signer.strip_prefix(source).is_some_and(|rest| rest.starts_with("/.github/workflows/"));
                ensure!(own, "built by the workflow {signer}");
                ensure!(text("runnerEnvironment")? == "github-hosted", "built on {}", text("runnerEnvironment")?);
                commits.push(text("sourceRepositoryDigest")?.to_owned());
                let statement = &result["statement"];
                ensure!(statement["predicateType"].as_str() == Some(PREDICATE), "another kind of attestation");
                for subject in statement["subject"].as_array().context("no subjects")? {
                    let name = subject["name"].as_str().context("a subject without a name")?;
                    let hash = subject["digest"]["sha256"].as_str().and_then(Hash::parse);
                    let hash = hash.with_context(|| format!("{name}: no sha256"))?;
                    let other = files.insert(name.to_owned(), hash).filter(|known| *known != hash);
                    ensure!(other.is_none(), "{name}: attested twice with different bytes");
                }
            }
        }
        commits.dedup();
        let one: [String; 1] = commits.try_into().map_err(|all| anyhow::anyhow!("not of one commit: {all:?}"))?;
        let [commit] = one;
        Ok(Self { commit, files })
    }

    pub fn differs(&self, listed: &Listed) -> Vec<String> {
        let platform = listed.list.platform;
        let of = |path: &str| self.files.get(&name(platform, path));
        let files = listed.list.files.iter().filter_map(|file| match of(file.path.as_str()) {
            Some(hash) if *hash == file.hash => None,
            Some(_) => Some(format!("{}: other bytes than the attested file", file.path)),
            None => Some(format!("{}: not attested", file.path)),
        });
        let commit = listed.list.commit.as_deref().filter(|commit| *commit != self.commit);
        let commit =
            commit.map(|commit| format!("the list names the commit {commit}, the build was of {}", self.commit));
        commit.into_iter().chain(files).collect()
    }
}

pub fn name(platform: Platform, path: &str) -> String {
    format!("{}/{}", platform.name(), path.strip_prefix("app/").unwrap_or(path))
}
