// MCP (Model Context Protocol) 模块
// 提供 AI 访问剪贴板的能力

pub mod config;
pub mod lock_file;
pub mod protocol;
#[cfg(feature = "mcp-server")]
pub mod server;
pub mod tools;

pub use config::McpConfig;
#[cfg(feature = "mcp-server")]
pub use server::McpServer;
