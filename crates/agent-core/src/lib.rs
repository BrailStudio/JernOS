//! agent-core: the headless brain of Jern OS.
//! No UI dependencies, so it can later run as a daemon, CLI, or service.

pub mod agent;
pub mod browser;
pub mod embed;
pub mod error;
pub mod ext;
pub mod git;
pub mod governor;
pub mod mcp;
pub mod memory;
pub mod plugins;
pub mod provider;
pub mod router;
pub mod secrets;
pub mod settings;
pub mod setup;
pub mod speech;
pub mod tools;
pub mod update;
pub mod workspace;

pub use agent::{Agent, AgentEvent, ApprovalRequest, Host};
pub use error::{AgentError, Result};
pub use governor::{Governor, Heavy, MemStatus};
pub use memory::{AuditRow, Memory, NoteRow};
pub use provider::{Message, Ollama, Provider};
pub use settings::{CloudProvider, EnvVar, McpServer, Settings};
pub use tools::{tool_list, Risk, ToolInfo};
