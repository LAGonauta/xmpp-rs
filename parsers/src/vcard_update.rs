// Copyright (c) 2024 xmpp-rs contributors.
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! This module implements vCard avatar updates defined in
//! [XEP-0153](https://xmpp.org/extensions/xep-0153.html).
//!
//! Specifically, as it appears in <presence> stanzas, as shown in this example:
//! https://xmpp.org/extensions/xep-0153.html#example-3
//!
//! Only the <PHOTO> element is supported as a member of <vCard> at the moment.
//! For [XEP-0054](https://xmpp.org/extensions/xep-0054.html) vCard support,
//! see [`vcard`][crate::vcard] module.

use crate::util::helpers::Hex;

generate_element!(
    /// The presence payload for an avatar VCard update
    VCardUpdate, "x", VCARD_UPDATE,
    children: [
        /// The photo element. Is empty if "a client is not yet ready to advertise an image".
        photo: Option<Photo> = ("photo", VCARD_UPDATE) => Photo,
    ]
);

generate_element!(
    /// The photo element containing the avatar metadata
    Photo, "photo", VCARD_UPDATE,
    text: (
        /// The SHA1 hash of the avatar. Empty when there is no photo.
        data: Hex<Vec<u8>>
    )
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Element;
    use std::str::FromStr;

    #[test]
    fn test_vcard_update() {
        // Test xml stolen from https://xmpp.org/extensions/xep-0153.html#example-3
        let test_vcard = r"<x xmlns='vcard-temp:x:update'>
    <photo>01b87fcd030b72895ff8e88db57ec525450f000d</photo>
  </x>";

        let test_vcard = Element::from_str(&test_vcard).expect("Failed to parse XML");
        let test_vcard = VCardUpdate::try_from(test_vcard).expect("Failed to parse vCardUpdate");

        let photo = test_vcard.photo.expect("No photo found");

        // Convert to lowercase hex:
        let hex_bytes = Hex::encode(&photo.data).expect("Failed to encode to hex");

        assert_eq!(
            hex_bytes,
            "01b87fcd030b72895ff8e88db57ec525450f000d"
        );
    }
}
