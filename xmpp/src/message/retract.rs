//! Module relating to message retractions under XEP-0424.

use crate::message::infer_context::{infer_incoming_message_context, InferredMessageContext};
use crate::message::MucMessageId;
use crate::parsers::message::Message;
use crate::parsers::retraction::Retract;
use crate::{parsers, Agent, Element, Event, Id, Jid};
use tokio_xmpp::connect::ServerConnector;

/// Request a message retraction according to XEP-0424.
///
/// Note: this is for the user's own messages, not for moderating messages in a MUC room.
///
/// # Arguments
/// * `agent`: The agent to use to send the retraction request.
/// * `recipient`: The JID of the recipient of the message to retract.
/// * `to_retract_id`: The ID of the message to retract.
///
/// # Panics
/// This method panics if the stanza could not be sent.
///
/// The future completes once the retraction request has been sent.
pub async fn request_retraction<C: ServerConnector>(
    agent: &mut Agent<C>,
    recipient: Jid,
    to_retract_id: Id,
) {
    // Create a message stanza with a Retract payload.
    let message = Message::new(Some(recipient.into())).with_payload(parsers::retraction::Retract {
        id: to_retract_id.unwrap(),
    });

    // Send the message.
    agent
        .client
        .send_stanza(message.into())
        .await
        .expect("Failed to send retraction request");
}

/// Request a message retraction according to XEP-0424.
///
/// Note: this is for the user's own messages, not for moderating messages in a MUC room.
///
/// # Arguments
/// * `agent`: The agent to use to send the retraction request.
/// * `recipient`: The JID of the recipient of the message to retract.
/// * `to_retract_id`: The ID of the message to retract.
///
/// # Panics
/// This method panics if the stanza could not be sent.
///
/// The future completes once the retraction request has been sent.
pub async fn request_retraction_in_groupchat<C: ServerConnector>(
    agent: &mut Agent<C>,
    recipient: Jid,
    to_retract_id: &MucMessageId,
) {
    // Create a message stanza with a Retract payload.
    let message = Message::new(Some(recipient.into())).with_payload(parsers::retraction::Retract {
        id: to_retract_id
            .sender_assigned_id // In XEP-0424, the sender-assigned ID is used to identify the message.
            .clone()
            .unwrap(),
    });

    // Send the message.
    agent
        .client
        .send_stanza(message.into())
        .await
        .expect("Failed to send retraction request");
}

/// Handle a message with a retraction payload.
///
/// # Arguments
/// * `message`: The message containing the retraction.
/// * `from`: The JID of the sender of the message.
/// * `child`: The un-parsed retraction payload.
pub(crate) fn handle_retract(message: &Message, from: &Jid, child: Element) -> Event {
    // Parse the retraction.
    let retraction = Retract::try_from(child).expect("Failed to parse retraction");

    match infer_incoming_message_context(&message).expect("Failed to infer message context") {
        // Direct message => emit a ChatMessageRetracted event.
        InferredMessageContext::Direct { .. } => {
            Event::ChatMessageRetracted(Some(retraction.id), from.to_bare())
        }
        // MUC message => emit a RoomMessageRetracted event.
        InferredMessageContext::MucPublic { in_room } => {
            Event::RoomMessageRetracted(
                MucMessageId {
                    sender_assigned_id: Some(retraction.id),
                    room_assigned_id: None, // Retractions always use the sender-assigned ID, see the examples in XEP-0424.
                },
                in_room.clone(),
                from.resource_str().map(String::from).unwrap(),
            )
        }
        // MUC private message => emit a RoomPrivateMessageRetracted event.
        InferredMessageContext::MucPrivate {
            in_room,
            with_member: _,
        } => {
            Event::RoomMessageRetracted(
                MucMessageId {
                    sender_assigned_id: Some(retraction.id),
                    room_assigned_id: None, // Retractions always use the sender-assigned ID, see the examples in XEP-0424.
                },
                in_room.clone(),
                from.resource_str().map(String::from).unwrap(),
            )
        }
    }
}
