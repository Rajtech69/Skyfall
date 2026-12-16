//! Client-side safety enforcement (defense in depth).
//!
//! The brain runs the authoritative safety gate, but the client refuses on
//! its own too: a compromised or buggy brain must not be able to make the
//! client click through UAC or type into password fields.

use skyfall_protocol::{Action, Mode, RiskCategory, SafetyClass, SafetyInfo};

/// What the client does with an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientVerdict {
    /// Execute now.
    Execute,
    /// Refuse; reason explains why (sent back in action_result.error).
    Refuse(RefusalReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalReason {
    /// Safety class was `blocked`.
    BlockedByGate,
    /// Safety class was `needs_confirmation`: the confirm flow must run first.
    Unconfirmed,
    /// Guide mode only permits overlay-only actions.
    GuideMode,
    /// Password fields and UAC prompts are never touched, whatever the class says.
    HardRule(RiskCategory),
}

/// Decide whether the client may execute an action right now.
///
/// Order matters: hard rules win over everything; blocked beats unconfirmed;
/// guide mode beats the rest.
pub fn client_may_execute(action: &Action, safety: &SafetyInfo, mode: Mode) -> ClientVerdict {
    // 1. Hard never-rules, regardless of what the brain claims.
    if matches!(safety.category, RiskCategory::Password | RiskCategory::Uac) {
        return ClientVerdict::Refuse(RefusalReason::HardRule(safety.category));
    }
    // 2. The gate's verdict.
    match safety.class {
        SafetyClass::Blocked => return ClientVerdict::Refuse(RefusalReason::BlockedByGate),
        SafetyClass::NeedsConfirmation => return ClientVerdict::Refuse(RefusalReason::Unconfirmed),
        SafetyClass::Safe | SafetyClass::Confirmed => {}
    }
    // 3. Guide mode never injects input.
    if mode == Mode::Guide && !action.is_overlay_only() {
        return ClientVerdict::Refuse(RefusalReason::GuideMode);
    }
    ClientVerdict::Execute
}

#[cfg(test)]
mod tests {
    use super::*;
    use skyfall_protocol::{ClickButton, ImageRect};

    fn click() -> Action {
        Action::Click { x: 10, y: 10, button: ClickButton::Left, clicks: 1 }
    }

    fn point() -> Action {
        Action::PointAt { x: 5, y: 5 }
    }

    fn safety(class: SafetyClass, category: RiskCategory) -> SafetyInfo {
        SafetyInfo { class, category, rule_ids: vec![] }
    }

    #[test]
    fn safe_click_in_act_mode_executes() {
        assert_eq!(
            client_may_execute(&click(), &safety(SafetyClass::Safe, RiskCategory::NoneRisk), Mode::Act),
            ClientVerdict::Execute
        );
    }

    #[test]
    fn blocked_never_executes() {
        assert_eq!(
            client_may_execute(&click(), &safety(SafetyClass::Blocked, RiskCategory::Payment), Mode::Act),
            ClientVerdict::Refuse(RefusalReason::BlockedByGate)
        );
    }

    #[test]
    fn needs_confirmation_not_executable_directly() {
        assert_eq!(
            client_may_execute(&click(), &safety(SafetyClass::NeedsConfirmation, RiskCategory::SendMessage), Mode::Act),
            ClientVerdict::Refuse(RefusalReason::Unconfirmed)
        );
    }

    #[test]
    fn confirmed_executes() {
        assert_eq!(
            client_may_execute(&click(), &safety(SafetyClass::Confirmed, RiskCategory::SendMessage), Mode::Act),
            ClientVerdict::Execute
        );
    }

    #[test]
    fn guide_mode_blocks_input_actions() {
        assert_eq!(
            client_may_execute(&click(), &safety(SafetyClass::Safe, RiskCategory::NoneRisk), Mode::Guide),
            ClientVerdict::Refuse(RefusalReason::GuideMode)
        );
    }

    #[test]
    fn guide_mode_allows_overlay_actions() {
        assert_eq!(
            client_may_execute(&point(), &safety(SafetyClass::Safe, RiskCategory::NoneRisk), Mode::Guide),
            ClientVerdict::Execute
        );
        assert_eq!(
            client_may_execute(
                &Action::Highlight { rect: ImageRect { x: 0, y: 0, w: 10, h: 10 } },
                &safety(SafetyClass::Safe, RiskCategory::NoneRisk),
                Mode::Guide
            ),
            ClientVerdict::Execute
        );
    }

    #[test]
    fn password_and_uac_are_hard_blocked_even_if_safe() {
        // A buggy/compromised brain claiming "safe" cannot override this.
        assert_eq!(
            client_may_execute(&click(), &safety(SafetyClass::Safe, RiskCategory::Password), Mode::Act),
            ClientVerdict::Refuse(RefusalReason::HardRule(RiskCategory::Password))
        );
        assert_eq!(
            client_may_execute(&click(), &safety(SafetyClass::Confirmed, RiskCategory::Uac), Mode::Act),
            ClientVerdict::Refuse(RefusalReason::HardRule(RiskCategory::Uac))
        );
    }
}
