use xmpp::{ClientBuilder, Event};

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    env_logger::init();

    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        println!("Usage: {} <jid> <password>", args[0]);
        std::process::exit(1);
    }
    let jid = &args[1];
    let password = &args[2];

    let mut agent = ClientBuilder::new(jid, password).build().await?;
    while let Some(events) = agent.wait_for_events().await {
        for event in events {
            println!("{:?}", &event);
            if let Event::ChatMessage(from, body) = event {
                agent.send_encrypted_message(from, body.0).await;
            }
        }
    }

    Ok(())
}
