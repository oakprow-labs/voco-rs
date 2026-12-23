## PR #98 — 2026-12-19

M5a framework adapter survey. Chosen: record the three frameworks with hook, source, version and licence in docs/api-m5a.md, and defer all three adapters.

Rejected: (a) a std-only Rust "adapter" with a fake model; it would test nothing real, and the spec says an adapter is not faked (the reasoning is the author's own). (b) Dropping LangGraph as hookless; its stream writer lets any node call a client, so it is deferred as already reachable through MCP. (c) Adding a Python or TypeScript package now; it would add a toolchain and a CI job, which needs GP's OK.

Revisit: GP allows a non-Rust adapter directory, or an adapter appears that needs only the Rust side; change it by adding a new crate or package and one passing example per adapter.

Sources:
- https://docs.langchain.com/oss/python/langgraph/streaming
- https://openai.github.io/openai-agents-python/voice/pipeline/
- https://openai.github.io/openai-agents-python/voice/quickstart/
- https://ai-sdk.dev/providers/community-providers/custom-providers
- https://github.com/langchain-ai/langgraph/blob/main/LICENSE
- https://github.com/openai/openai-agents-python/blob/main/LICENSE
- https://github.com/vercel/ai/blob/main/LICENSE
Version data came from the GitHub releases API.
