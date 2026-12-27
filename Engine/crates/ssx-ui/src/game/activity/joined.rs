use ssx_ridernet_proto::activityfeed::{PostId, WallPost};
use ssx_ridernet_proto::online::Online;
use ssx_ridernet_proto::wall::LiveEventJoined;
use ssx_ridernet_proto::{DropKey, EntityId};

use super::wall::Wall;
use crate::game::liveevents::brackets::NONE;
use crate::game::liveevents::cache::EventCache;
use crate::game::liveevents::clock::remaining_ms;
use crate::game::liveevents::competing::{JoinedPost, friend_score, friend_takes, own_refused};

pub const KIND: u32 = 9;

pub struct Joined<'a> {
    pub online: &'a mut dyn Online,
    pub events: &'a mut EventCache,
    pub own: Option<EntityId>,
    pub drops: &'a dyn Fn(DropKey) -> bool,
    pub race: &'a dyn Fn(DropKey) -> bool,
    pub now: u32,
}

pub fn joined(wall: &mut Wall, j: &mut Joined<'_>, post: &WallPost, data: &LiveEventJoined) -> bool {
    if !(j.drops)(data.drop) {
        return false;
    }
    let own = j.own == Some(post.sender);
    let score = data.unk_bscr.unwrap_or(NONE);
    let race = (j.race)(data.drop);
    let mut take = true;
    let mut kept = NONE;
    let found = match j.events.get(data.event) {
        Some(e) => {
            if own {
                if own_refused(race, score, e.best) {
                    wall.delete(j.online, post.post);
                    take = false;
                } else {
                    kept = post.post.get();
                    // PORT(choice): the post the entry keeps (+0x260, its `MGID`) is deleted only when it is another
                    // post than the one read; the same post read again stays (the user's decision of 2026-12-27). The
                    // console deleted it unconditionally (retail 0x8245B2E8…0x8245B300, title update 3.02 +0x264 at
                    // TU2 0x824236F8…0x82423710, no compare with the read post's `MGID`), and a second sync in one
                    // session (a new friend's notice, the feed op 0x82460D20, keeps the cache's entries) reads the
                    // creator's own joined post again, so the creator's client deleted it and its friends lost the
                    // creator's custom events from their next session on. A newer post replacing an older one (each
                    // result's re-post has a new `MGID`, 0x8245DDF8 from 0x82425C68) still deletes the older.
                    if let Some(old) = PostId::new(e.post).filter(|_| e.post != NONE && e.post != kept) {
                        wall.delete(j.online, old);
                    }
                }
            } else if let Some(k) = friend_score(e, post.sender) {
                take = friend_takes(race, score, k);
            }
            if remaining_ms(e.ends_at, j.now) == 0 {
                wall.delete(j.online, post.post);
                take = false;
            }
            true
        }
        None => {
            if own {
                kept = post.post.get();
            }
            false
        }
    };
    if found && !take {
        return false;
    }
    let p = JoinedPost {
        event: data.event,
        track: data.drop,
        score,
        ends_at: data.unk_expr,
        fee: data.unk_efee,
        author: post.sender,
        unk_sprt: data.unk_sprt,
        post: kept,
    };
    j.events.joined_post(j.online, j.own, &p);
    true
}
