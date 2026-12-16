//! Instance manager using Windows named pipes.

use crate::InstanceCommand;
use anyhow::Result;

pub struct InstanceManager {
    pipe_name: String,
}

impl InstanceManager {
    pub fn new(profile: &str) -> Self {
        Self {
            pipe_name: format!("\\\\.\\pipe\\xbemod_{}", profile),
        }
    }

    pub fn pipe_name(&self) -> &str {
        &self.pipe_name
    }

    pub fn acquire_lock(&self) -> Result<InstanceLock> {
        // Placeholder: named pipe server creation goes here.
        Ok(InstanceLock { pipe_name: self.pipe_name.clone() })
    }

    pub fn send_command(&self, _cmd: InstanceCommand) -> Result<()> {
        // Placeholder: send command via named pipe client.
        Ok(())
    }
}

pub struct InstanceLock {
    #[allow(dead_code)]
    pipe_name: String,
}

impl InstanceLock {
    pub fn release(self) {
        // No-op placeholder
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipe_name_format() {
        let mgr = InstanceManager::new("MyVillage");
        assert_eq!(mgr.pipe_name(), r"\\.\pipe\xbemod_MyVillage");
    }
}
