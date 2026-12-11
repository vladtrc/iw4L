pub(crate) fn stamp_client_edge<const EDGE: u8>() {
    if EDGE > 2 {
        client_toc_span(EDGE as usize - 1).end();
    }
    if EDGE == 2 {
        perf::span!("Update", "iw4l.sim", begin);
    }
    if (EDGE as usize) < 10 {
        client_toc_span(EDGE as usize).begin();
    }
    if EDGE as usize == 10 {
        perf::span!("Update", "iw4l.sim", end);
    }
}

pub(crate) fn stamp_preupdate_edge<const EDGE: u8>() {
    if EDGE == 0 {
        perf::span!("PreUpdate", "iw4l.sim", begin);
    }
    if EDGE > 0 {
        client_toc_span(EDGE as usize - 1).end();
    }
    if EDGE < 2 {
        client_toc_span(EDGE as usize).begin();
    }
    if EDGE == 2 {
        perf::span!("PreUpdate", "iw4l.sim", end);
    }
}

fn client_toc_span(slot: usize) -> perf::Span {
    match slot {
        0 => perf::span!("Load", "iw4l.sim", handle),
        1 => perf::span!("Receive", "iw4l.sim", handle),
        2 => perf::span!("Reconcile", "iw4l.sim", handle),
        3 => perf::span!("Input", "iw4l.sim", handle),
        4 => perf::span!("Predict", "iw4l.sim", handle),
        5 => perf::span!("Send", "iw4l.sim", handle),
        6 => perf::span!("Present", "iw4l.sim", handle),
        7 => perf::span!("Ui", "iw4l.sim", handle),
        8 => perf::span!("Effects", "iw4l.sim", handle),
        9 => perf::span!("Diag", "iw4l.sim", handle),
        _ => unreachable!("client phase slot {slot}"),
    }
}
