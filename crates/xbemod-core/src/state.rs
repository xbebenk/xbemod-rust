//! Bot runtime state machine.

/// Bot runtime state.
#[derive(Debug, Clone)]
pub enum BotState {
    Idle,
    Running,
    OnMainScreen,
    InVillage,
    Attacking,
    Searching,
    Error(String),
    Stopped,
}

impl Default for BotState {
    fn default() -> Self {
        BotState::Idle
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_idle() {
        assert!(matches!(BotState::default(), BotState::Idle));
    }
}
