use frame::ViewSubject;

pub fn publish_view_subject(frame: &mut frame::FrameState, net: &net::NetState) {
    let ps = net.presented.player(net.local_present_client.0);
    frame.view_subject = match ps {
        None => ViewSubject::None,
        Some(p) if !p.is_live_frame() => {
            let focus = u32::try_from(p.kill_cam_client_num).ok();
            ViewSubject(frame::ViewSubjectValue::Seat {
                viewer: net.local_present_client.0.0,
                focus,
            })
        }
        Some(_) => ViewSubject(frame::ViewSubjectValue::Own {
            client: net.local_present_client.0.0,
        }),
    };
}
