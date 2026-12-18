# Wave 6 Follow-Up Brief: Support, AI/MCP/Voice & Admin Operations (66 routers)

- **Plugins**: `hesabix-plugin-support`, `hesabix-plugin-ai`, `hesabix-plugin-admin`
- **Upstream Routers (66)**: 11 support routers, 17 AI/MCP/voice routers, 38 admin operations routers (full list in `rust/MAP.md`).
- **Offline Tier**: `OnlineOnly`.
- **Security**: Strict tenant-pinned MCP API keys (`R-11`), mandatory `allow_sink(..., DataSink::AiMcpSummary)` redaction gate (`R-14`), audit logging for all admin mutations, and `PinnedPublicResolver` for AI provider endpoints (`R-12`).
