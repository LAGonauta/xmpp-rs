// Copyright (c) XMPP-RS Contributors
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

use crate::pubsub::InvalidOption;
use std::str::FromStr;

/// The sending behavior when subscribing to a given pubsub node.
pub enum SendLastPublished {
    /// Do not auto-send.
    Never,
    /// Send on subscription.
    OnSub,
    /// Send on subscription and on presence.
    OnSubAndPresence,
}

impl ToString for SendLastPublished {
    fn to_string(&self) -> String {
        match self {
            SendLastPublished::Never => "never",
            SendLastPublished::OnSub => "on_sub",
            SendLastPublished::OnSubAndPresence => "on_sub_and_presence",
        }
        .to_string()
    }
}

impl FromStr for SendLastPublished {
    type Err = InvalidOption;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "never" => Ok(SendLastPublished::Never),
            "on_sub" => Ok(SendLastPublished::OnSub),
            "on_sub_and_presence" => Ok(SendLastPublished::OnSubAndPresence),
            _ => Err(InvalidOption),
        }
    }
}
