//! A small assistant that streams its answer, calls a tool and returns structured output. It
//! talks to the model server in `G1_LLM_URL` (with `G1_LLM_MODEL`), or to a scripted fake server.

#![allow(clippy::print_stdout)]

use std::io::Write;
use std::time::Duration;

use g1::llm::{
    Client, DeJson, Event, FakeChat, FakeReply, FakeServer, Format, Message, Options, Request,
    Schema, Tool, nanoserde,
};

#[derive(Schema, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct WeatherArgs {
    /// City name, in English.
    city: String,
}

#[derive(Debug, Schema, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
enum Sky {
    Clear,
    Cloudy,
    Rainy,
}

/// A packing advice for a trip.
#[derive(Schema, DeJson)]
#[nserde(crate = "g1::llm::nanoserde")]
struct Advice {
    sky: Sky,
    umbrella: bool,
    /// At most three items.
    pack: Vec<String>,
}

fn main() -> Result<(), g1::llm::Error> {
    let (_fake, options) = server();
    let client = Client::new(options);

    println!("== streaming");
    let mut request = Request {
        messages: vec![Message::user("Say hello in one short sentence.")],
        max_tokens: Some(100),
        ..Default::default()
    };
    let answer = client.chat_stream(&request, |event| {
        match event {
            Event::Reasoning(text) => print!("\x1b[2m{text}\x1b[0m"),
            Event::Text(text) => print!("{text}"),
            Event::ToolCall { .. } => {}
        }
        let _ = std::io::stdout().flush();
    })?;
    let usage = answer.usage;
    println!(
        "\n{} tokens in, {} out, first token after {:?}, {:?} in total",
        usage.input_tokens,
        usage.output_tokens,
        usage.time_to_first_token.unwrap_or_default(),
        usage.duration
    );

    println!("== tool call");
    request.messages = vec![Message::user("What is the weather in Gent right now?")];
    request.tools = vec![Tool::new::<WeatherArgs>(
        "weather",
        "Current weather in a city",
    )];
    loop {
        let response = client.chat(&request)?;
        if response.tool_calls.is_empty() {
            println!("{}", response.text);
            break;
        }
        request.messages.push(response.message());
        for call in &response.tool_calls {
            let args: WeatherArgs = call.args()?;
            println!("model calls {}({})", call.name, args.city);
            request
                .messages
                .push(Message::tool_result(call, "light rain, 12 °C"));
        }
    }

    println!("== structured output");
    request.tools.clear();
    request
        .messages
        .push(Message::user("Give me packing advice for the trip."));
    request.format = Format::schema::<Advice>();
    let advice: Advice = client.chat(&request)?.json()?;
    println!(
        "sky: {:?}, umbrella: {}, pack: {}",
        advice.sky,
        advice.umbrella,
        advice.pack.join(", ")
    );
    Ok(())
}

fn server() -> (Option<FakeServer>, Options) {
    if let Ok(url) = std::env::var("G1_LLM_URL") {
        let options = Options {
            base_url: url,
            model: std::env::var("G1_LLM_MODEL").unwrap_or_default(),
            api_key: std::env::var("G1_LLM_KEY").unwrap_or_default(),
            ..Default::default()
        };
        return (None, options);
    }
    println!("(G1_LLM_URL is not set: using a scripted fake server)");
    let fake = FakeServer::start(vec![
        FakeReply::Chat(FakeChat {
            reasoning: "A friendly greeting will do.".into(),
            text: "Hello from a scripted model!".into(),
            delay: Duration::from_millis(80),
            ..Default::default()
        }),
        FakeReply::tool_call("weather", r#"{"city":"Gent"}"#),
        FakeReply::text("It is raining lightly in Gent, at 12 °C."),
        FakeReply::text(r#"{"sky":"Rainy","umbrella":true,"pack":["umbrella","raincoat"]}"#),
    ])
    .expect("start the fake server");
    let options = fake.options();
    (Some(fake), options)
}
