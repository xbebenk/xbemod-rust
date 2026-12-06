//! IPC command protocol.

use serde::{Deserialize, Serialize};

/// Commands that can be sent between bot instances.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum InstanceCommand {
    Pause,
    Resume,
    Stop,
    ReloadConfig,
    SwitchProfile(String),
    GetStatus,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialize_command() {
        let cmd = InstanceCommand::Pause;
        let json = serde_json::to_string(&cmd).unwrap();
        assert_eq!(json, r#""Pause""#);
    }
}
