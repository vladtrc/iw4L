use net::{ActionEnqueueError, NetState, look_angles_from_degrees};
use sim::{ClientAction, ClientId};

pub(crate) fn push_client_action(
    net: &mut NetState,
    client: ClientId,
    action: ClientAction,
) -> Result<(), ActionEnqueueError> {
    let angles = match &action {
        ClientAction::Move { angles, .. } => Some(*angles),
        _ => None,
    };
    net.action_inbox.push(client, action)?;
    if let Some(angles) = angles {
        net.look_state.angles = look_angles_from_degrees(angles);
    }
    Ok(())
}
