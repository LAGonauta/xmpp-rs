use crate::{Act, Agent, Error};
use std::str::FromStr;
use xmpp_parsers::{message::Message, Element, Jid, JidParseError};

pub struct MessageAction {
    pub jid: Jid,
    pub msg: String,
    pub lang: String,
}

#[async_trait::async_trait]
impl Act<()> for MessageAction {
    async fn act(self, agent: &mut Agent) -> Result<(), Error> {
        agent.client.send_stanza(self.into()).await?;
        Ok(())
    }
}

impl From<MessageAction> for Element {
    fn from(action: MessageAction) -> Element {
        let MessageAction { jid, msg, lang } = action;

        Message::chat(Some(jid.into())).with_body(lang, msg).into()
    }
}

impl MessageAction {
    /// Generates a new action to send a private message to a parsed [`Jid`]. By default,
    /// the language used in the message is considered unknown.
    pub fn new<T: Into<Jid>, U: AsRef<str>>(jid: T, msg: U) -> MessageAction {
        MessageAction {
            jid: jid.into(),
            msg: msg.as_ref().to_string(),
            lang: "".to_string(),
        }
    }

    /// Generates a new action to send a private message to a stringy JID. By default,
    /// the language used in the message is considered unknown. Errors if the recipient Jid cannot be
    /// parsed into a [`Jid`].
    pub fn new_str<T: AsRef<str>, U: AsRef<str>>(
        jid: T,
        msg: U,
    ) -> Result<MessageAction, JidParseError> {
        Ok(MessageAction {
            jid: Jid::from_str(jid.as_ref())?,
            msg: msg.as_ref().to_string(),
            lang: "".to_string(),
        })
    }

    /// Specify the language your message is written in, if you know it.
    pub fn lang(mut self, lang: &str) -> MessageAction {
        self.lang = lang.to_string();
        self
    }
}
