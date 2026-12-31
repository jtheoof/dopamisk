//! What Nearby is about: whoever the map follows, or a system the player
//! chose. It's one of them, never both and never neither.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum About {
    Following,
    /// A system chosen, or the one it was about when following stopped.
    System(usize),
    /// Not following, and nobody's location is known yet: it's about the
    /// first that is.
    Waiting,
}

impl About {
    /// As it was left: of both, following wins.
    pub fn new(follow: bool, chosen: Option<usize>) -> Self {
        match (follow, chosen) {
            (true, _) => About::Following,
            (false, Some(system)) => About::System(system),
            (false, None) => About::Waiting,
        }
    }

    pub fn follows(self) -> bool {
        self == About::Following
    }

    pub fn chosen(self) -> Option<usize> {
        match self {
            About::System(system) => Some(system),
            About::Following | About::Waiting => None,
        }
    }

    /// The system it's about. `home`: where the character followed is.
    pub fn centre(self, home: Option<usize>) -> Option<usize> {
        match self {
            About::Following => home,
            _ => self.chosen(),
        }
    }

    /// Stop following: it stays where it is.
    pub fn stay(&mut self, home: Option<usize>) {
        if self.follows() {
            *self = About::new(false, home);
        }
    }

    /// Somebody's location is known: `home`, the main's.
    pub fn known(&mut self, home: Option<usize>) {
        if *self == About::Waiting {
            *self = About::new(false, home);
        }
    }

    /// The player chose a system; without one it's following again.
    pub fn choose(&mut self, system: Option<usize>) {
        *self = About::new(system.is_none(), system);
    }

    /// Back at a place, left while following or not, with the system chosen
    /// there if it's Nearby.
    pub fn back(&mut self, follow: bool, chosen: Option<usize>) {
        if follow || chosen.is_some() {
            self.choose(chosen);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Option<usize> = Some(1);
    const THERE: Option<usize> = Some(2);
    const OTHER: Option<usize> = Some(3);

    #[test]
    fn followed_it_is_about_them_wherever_they_go() {
        let about = About::Following;
        // A jump, or the character of another client.
        assert_eq!(about.centre(HERE), HERE);
        assert_eq!(about.centre(THERE), THERE);
        assert_eq!(about.centre(None), None, "nobody knows where they are");
        assert_eq!(about.chosen(), None);
    }

    #[test]
    fn a_system_chosen_stops_following() {
        for system in [HERE, OTHER] {
            let mut about = About::Following;
            about.choose(system);
            assert!(!about.follows());
            assert_eq!(about.centre(THERE), system);
        }
    }

    #[test]
    fn not_following_any_more_it_stays_where_it_is() {
        let mut about = About::Following;
        about.stay(HERE);
        assert_eq!(about.chosen(), HERE);
        assert_eq!(about.centre(THERE), HERE);
        // Once: another region opened later moves nothing.
        about.stay(THERE);
        assert_eq!(about.chosen(), HERE);
    }

    #[test]
    fn with_nothing_chosen_it_follows_again() {
        let mut about = About::System(3);
        about.choose(None);
        assert_eq!(about, About::Following);
    }

    #[test]
    fn of_both_saved_following_wins() {
        let mut about = About::new(true, OTHER);
        assert_eq!(about.centre(HERE), HERE);
        assert_eq!(about.centre(None), None, "not the one from before");
        about.stay(HERE);
        assert_eq!(about.chosen(), HERE, "it doesn't come back");
    }

    #[test]
    fn of_neither_saved_it_is_where_they_are_at_the_start() {
        let mut about = About::new(false, None);
        assert_eq!(about.centre(None), None);
        about.known(None);
        assert_eq!(about, About::Waiting);
        about.known(HERE);
        about.known(THERE);
        assert!(!about.follows());
        assert_eq!(about.centre(THERE), HERE);
        let mut about = About::Following;
        about.known(HERE);
        assert_eq!(about, About::Following);
    }

    #[test]
    fn back_is_as_it_was_left() {
        // From a system chosen to following, and forward again.
        let mut about = About::System(3);
        about.back(true, None);
        assert_eq!(about, About::Following);
        about.back(false, OTHER);
        assert_eq!(about, About::System(3));
        // To a region, left without following.
        about.back(false, None);
        assert_eq!(about, About::System(3));
    }
}
