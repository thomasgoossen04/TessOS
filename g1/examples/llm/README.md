# g1-llm example

`g1-llm` is a client for OpenAI-compatible model servers such as llama.cpp's `llama-server`,
Ollama and vLLM. It streams answers as they are generated, cancels and times out requests, calls
tools and asks for structured output with JSON schemas derived from Rust structs, and reports token
counts and speed, all without an async runtime.

This example is a small assistant. It demonstrates:

- Streaming an answer piece by piece with `Client::chat_stream`, and the usage numbers.
- A tool declared with `Tool::new::<WeatherArgs>`, its call decoded with `ToolCall::args`, and the
  result sent back with `Message::tool_result`.
- Structured output with `Format::schema::<Advice>()` and `Response::json`.
- `#[derive(Schema)]` on structs and enums, with doc comments as descriptions.
- The scripted `FakeServer`, used when no real server is given.

Run it against the fake server:

```sh
cargo run -p example-llm
```

or against a real one, for example Ollama:

```sh
G1_LLM_URL=http://127.0.0.1:11434/v1 G1_LLM_MODEL=qwen3:8b cargo run -p example-llm
```

See [docs/llm/index.md](../../docs/llm/index.md) for the full guide.
