// Copyright (c) 2024 The crate authors
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

#[cfg(feature = "rustls-any-backend")]
use xmpp::tokio_xmpp::rustls;
use xmpp::{
    jid::BareJid,
    parsers::message::{Lang, Message},
    ClientBuilder, ClientType, Event,
};

use tokio_xmpp::{parsers::disco::DiscoInfoQuery, IqRequest};

use log::debug;
use std::env::args;
use std::str::FromStr;

#[cfg(all(
    feature = "rustls-any-backend",
    not(any(feature = "aws_lc_rs", feature = "ring"))
))]
compile_error!("using rustls (e.g. via the ktls feature) needs an enabled rustls backend feature (either aws_lc_rs or ring).");

#[tokio::main]
async fn main() -> Result<(), Option<xmpp::Error>> {
    env_logger::init();

    #[cfg(all(feature = "aws_lc_rs", not(feature = "ring")))]
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .expect("failed to install rustls crypto provider");

    #[cfg(all(feature = "ring"))]
    rustls::crypto::ring::default_provider()
        .install_default()
        .expect("failed to install rustls crypto provider");

    let args: Vec<String> = args().collect();
    if args.len() != 4 {
        println!("Usage: {} <jid> <password> <contact-jid>", args[0]);
        return Err(None);
    }

    let jid = BareJid::from_str(&args[1]).expect(&format!("Invalid JID: {}", &args[1]));
    let password = &args[2];
    let contact = BareJid::from_str(&args[3]).expect(&format!("Invalid JID: {}", &args[1]));

    // XMPP client instance
    let mut agent = ClientBuilder::new(jid, password)
        .set_client(ClientType::Bot, "xmpp-rs")
        .set_website("https://xmpp.rs")
        .build()
        .await;

    let events = agent.events();
    loop {
        match events.write().await.recv().await {
            Some(Event::Online) => {
                let message = Message::chat(Some(contact.clone().into()))
                    .with_body(Lang("".to_owned()), "Hello".to_owned());
                let _ = agent.send_message(message).await;
                let disco = DiscoInfoQuery { node: None };
                let req = IqRequest::Get(disco.into());
                let result = agent.send_iq(Some(contact.clone().into()), req).await;
                debug!("FOO: Disco Result: {result:?}");
                let _ = agent.disconnect().await;
            }
            Some(_) => (),
            None => break,
        };
    }

    Ok(())
}
