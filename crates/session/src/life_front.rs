use std::collections::{HashMap, HashSet};

use frame::{EventJournal, LifeEndCause, LifeEnded, LifeStartReason, LifeStarted};
use sim::ClientLifecycle;

#[derive(Default)]
pub(crate) struct LifeFrontCursors(HashMap<u32, LifeFrontCursor>);

#[derive(Clone, Copy, Debug)]
struct LifeFrontCursor {
    seq: u32,
    alive: bool,
}

pub fn publish_life_front(
    frame: &mut frame::FrameState,
    net: &net::NetState,
    session: &mut crate::SessionState,
) {
    let cursors = &mut session.life_front_cursors;
    let Some(snap) = net.presented.snapshot() else {
        cursors.0.clear();
        return;
    };
    let started = &mut frame.life_started;
    let ended = &mut frame.life_ended;

    let mut seen = HashSet::new();
    for (id, meta) in &snap.meta.clients {
        seen.insert(id.0);
        let alive = meta.lifecycle == ClientLifecycle::Alive;
        let seq = meta.life_sequence.0;
        let prev = cursors.0.get(&id.0).copied();
        match prev {
            None if alive => emit_started(started, id.0, seq),
            None => {}
            Some(prev) if prev.alive && alive && prev.seq != seq => {
                emit_ended(ended, id.0, prev.seq, LifeEndCause::Replaced);
                emit_started(started, id.0, seq);
            }
            Some(prev) if prev.alive && !alive => {
                emit_ended(ended, id.0, prev.seq, LifeEndCause::LeftAlive);
            }
            Some(prev) if !prev.alive && alive => {
                emit_started(started, id.0, seq);
            }
            Some(_) => {}
        }
        cursors.0.insert(id.0, LifeFrontCursor { seq, alive });
    }

    let dropped: Vec<(u32, LifeFrontCursor)> = cursors
        .0
        .iter()
        .filter(|(client, _)| !seen.contains(client))
        .map(|(client, cursor)| (*client, *cursor))
        .collect();
    for (client, prev) in dropped {
        cursors.0.remove(&client);
        if prev.alive {
            emit_ended(ended, client, prev.seq, LifeEndCause::Dropped);
        }
    }
}

fn emit_started(writer: &mut EventJournal<LifeStarted>, client: u32, life: u32) {
    writer.write(LifeStarted::wrap(frame::LifeStartedValue {
        client,
        life,
        reason: LifeStartReason::BecameAlive,
    }));
}

fn emit_ended(writer: &mut EventJournal<LifeEnded>, client: u32, life: u32, cause: LifeEndCause) {
    writer.write(LifeEnded::wrap(frame::LifeEndedValue {
        client,
        life,
        cause,
    }));
}
