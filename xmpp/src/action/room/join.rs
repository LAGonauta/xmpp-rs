use crate::{Act, Agent, Error};
use std::str::FromStr;
use xmpp_parsers::{
    muc::muc::{History, Muc},
    presence::Presence,
    BareJid, Element, JidParseError,
};

#[derive(Clone, Debug)]
pub struct RoomJoinAction {
    pub room: BareJid,
    pub nick: String,
    pub password: Option<String>,
    pub lang: Option<String>,
    pub status: Option<String>,
    pub history: Option<History>,
}

#[async_trait::async_trait]
impl Act<()> for RoomJoinAction {
    async fn act(self, agent: &mut Agent) -> Result<(), Error> {
        agent.client.send_stanza(self.clone().into()).await?;
        Ok(())
    }
}

impl From<RoomJoinAction> for Element {
    fn from(action: RoomJoinAction) -> Element {
        let RoomJoinAction {
            room,
            nick,
            password,
            lang,
            status,
            history,
        } = action;

        let mut muc = Muc::new();

        if let Some(history) = history {
            muc = muc.with_history(history);
        }

        if let Some(password) = password {
            muc = muc.with_password(password);
        }

        // TODO: type-safe
        let room_jid = room.with_resource_str(&nick).unwrap();

        let mut presence = Presence::available()
            .with_to(room_jid.clone())
            .with_payload(muc);

        if let Some(status) = status {
            // lang None is treated as unknown language (empty string)
            presence.set_status(lang.unwrap_or("".to_string()), status);
        }

        presence.into()
    }
}

impl RoomJoinAction {
    /// Creates an action to join a MUC chatroom from a parsed [`BareJid`]. By default,
    /// legacy history management is disabled.
    /// If you really need history from the MUC, you can use [`JoinRoomAction::history_default`], but be careful
    /// because there will be no way to distinguish them from normal live messages, see also:
    /// https://gitlab.com/xmpp-rs/xmpp-rs/-/issues/77
    pub fn new<T: Into<BareJid>, U: AsRef<str>>(room: T, nick: U) -> RoomJoinAction {
        RoomJoinAction {
            room: room.into(),
            nick: nick.as_ref().to_string(),
            password: None,
            lang: None,
            status: None,
            history: Some(History::new().with_maxchars(0)),
        }
    }

    /// Creates an action to join a MUC chatroom from a stringy bare JID. By default,
    /// legacy history management is disabled. Errors if the room JID is not parseable into a [`BareJid`].
    /// If you really need history from the MUC, you can use [`JoinRoomAction::history_default`], but be careful
    /// because there will be no way to distinguish them from normal live messages, see also:
    /// https://gitlab.com/xmpp-rs/xmpp-rs/-/issues/77
    pub fn new_str<T: AsRef<str>, U: AsRef<str>>(
        room: T,
        nick: U,
    ) -> Result<RoomJoinAction, JidParseError> {
        Ok(RoomJoinAction {
            room: BareJid::from_str(room.as_ref())?,
            nick: nick.as_ref().to_string(),
            password: None,
            lang: None,
            status: None,
            history: Some(History::new().with_maxchars(0)),
        })
    }

    /// Sets the nick associated with the client on the chatroom to be joined.
    pub fn nick(mut self, nick: &str) -> RoomJoinAction {
        self.nick = nick.to_string();
        self
    }

    /// Sets the password required to enter the MUC chatroom.
    pub fn password(mut self, password: &str) -> RoomJoinAction {
        self.password = Some(password.to_string());
        self
    }

    /// Sets a status associated with the client, when joining the room. The status
    /// should define a language associated with it, but None will be treated as explicitly
    /// not knowing the language, i.e. `xml:lang=""` as explained [here](https://gitlab.com/xmpp-rs/xmpp-rs/-/issues/80).
    pub fn status(mut self, lang: Option<String>, status: &str) -> RoomJoinAction {
        if let Some(lang) = lang {
            self.lang = Some(lang);
        }
        self.status = Some(status.to_string());
        self
    }

    /// Request the default history (as set by the server) from legacy MUC history.
    pub fn history_default(mut self) -> RoomJoinAction {
        self.history = None;
        self
    }
}
