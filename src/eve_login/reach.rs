//! Whose logins allow something, to say in the settings why it can't be
//! used, or for whom it isn't yet.

use super::{Known, Problem, Use};

/// Whose logins allow something: for the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
    /// All who are logged in, or it isn't known yet.
    All,
    /// All but these, of so many.
    Without(Vec<String>, usize),
    /// Nobody, as no login allows it.
    OldLogins,
    /// Nobody, as nobody is logged in.
    NoLogin,
    /// Nobody, as the logins can't be read.
    Trouble(Problem),
}

impl Reach {
    pub fn of(known: &Known, what: Use) -> Reach {
        let logins = match known {
            Known::Unread => return Reach::All,
            Known::Trouble(problem) => return Reach::Trouble(problem.clone()),
            Known::Read(logins) => logins,
        };
        let without = logins.iter().filter(|l| !l.allows(what));
        let without: Vec<String> = without.map(|l| l.name.clone()).collect();
        match (logins.len(), without.len()) {
            (0, _) => Reach::NoLogin,
            (_, 0) => Reach::All,
            (all, some) if all == some => Reach::OldLogins,
            (all, _) => Reach::Without(without, all),
        }
    }

    /// Whether anybody's does.
    pub fn anybody(&self) -> bool {
        matches!(self, Reach::All | Reach::Without(..))
    }

    /// What's missing, in a line.
    pub fn says(&self) -> Option<String> {
        match self {
            Reach::All => None,
            Reach::Without(who, all) => {
                let need = if who.len() == 1 { "needs" } else { "need" };
                Some(format!(
                    "{} of {all} characters {need} a new login.",
                    who.len()
                ))
            }
            Reach::OldLogins => Some("Needs a new login with EVE.".into()),
            Reach::NoLogin => Some("Needs a login with EVE.".into()),
            Reach::Trouble(problem) => Some(problem.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eve_login::Login;

    #[test]
    fn says_who_needs_to_log_in_again() {
        let ana = Login::made_up(1, "Ana Prime", &Use::ALL);
        let old = Login::made_up(2, "Ben Sample", &[Use::Docked]);
        let known = Known::Read(vec![ana.clone(), old]);
        let reach = Reach::of(&known, Use::Fleet);
        assert_eq!(reach, Reach::Without(vec!["Ben Sample".into()], 2));
        assert_eq!(
            reach.says().unwrap(),
            "1 of 2 characters needs a new login."
        );
        assert!(reach.anybody());
        assert_eq!(Reach::of(&Known::Read(vec![ana]), Use::Fleet), Reach::All);
        assert_eq!(Reach::of(&Known::Unread, Use::Fleet).says(), None);
        // Nobody's: the setting is disabled.
        let old = Login::made_up(2, "Ben Sample", &[Use::Docked]);
        let mut gone = Login::made_up(3, "Cid Solace", &Use::ALL);
        gone.taken_back = true;
        let nobody = [
            (Known::Read(vec![old, gone]), Reach::OldLogins),
            (Known::Read(Vec::new()), Reach::NoLogin),
            (
                Known::Trouble(Problem::Locked),
                Reach::Trouble(Problem::Locked),
            ),
        ];
        for (known, reach) in nobody {
            assert_eq!(Reach::of(&known, Use::Fleet), reach);
            assert!(!reach.anybody() && reach.says().is_some());
        }
    }
}
