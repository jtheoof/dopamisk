//! The filter in the form, complete or not.

use crate::assets::filter::{AssetSettings, Condition, Filter, Match, What};
use crate::eve_data;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Draft {
    /// The one it changes: None for a new one.
    pub original: Option<Filter>,
    pub name: String,
    pub matches: Match,
    pub lines: Vec<Line>,
    /// How many lines there ever were, for their IDs.
    lines_made: usize,
    /// The player wanted to leave without saving or cancelling.
    pub in_the_way: bool,
}

/// A condition, as far as it's made.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Tells it from the others in the form.
    pub id: usize,
    pub condition: Condition,
    /// Whose groups are offered, if it's about a group.
    pub category: String,
}

impl Draft {
    pub fn change(filter: &Filter) -> Draft {
        let mut draft = Draft {
            name: filter.name.clone(),
            matches: filter.matches,
            ..Draft::default()
        };
        for condition in &filter.conditions {
            let id = draft.add(condition.what);
            let line = draft.line(id).expect("it was just added");
            if condition.what == What::Group {
                line.category = category_of(&condition.value).unwrap_or_default().into();
            }
            line.condition = condition.clone();
        }
        draft.original = Some(filter.clone());
        draft
    }

    pub fn is_new(&self) -> bool {
        self.original.is_none()
    }

    pub fn line(&mut self, id: usize) -> Option<&mut Line> {
        self.lines.iter_mut().find(|l| l.id == id)
    }

    /// A condition without its value. Returns its ID.
    pub fn add(&mut self, what: What) -> usize {
        self.lines_made += 1;
        let id = self.lines_made;
        self.lines.push(Line {
            id,
            condition: blank(what),
            category: String::new(),
        });
        id
    }

    pub fn remove(&mut self, id: usize) {
        self.lines.retain(|l| l.id != id);
    }

    /// As it would be kept. Conditions without a value are in it, too.
    pub fn filter(&self) -> Filter {
        let mut conditions: Vec<Condition> =
            self.lines.iter().map(|l| l.condition.clone()).collect();
        for condition in &mut conditions {
            condition.value = condition.value.trim().into();
        }
        Filter {
            name: self.name.trim().into(),
            matches: self.matches,
            // A new one is made to be used; else it's as it was.
            on: self.original.as_ref().is_none_or(|o| o.on),
            conditions,
        }
    }

    pub fn is_changed(&self) -> bool {
        match &self.original {
            Some(original) => self.filter() != *original,
            None => !self.lines.is_empty() || !self.name.trim().is_empty(),
        }
    }

    /// What keeps it from being saved, in a sentence.
    pub fn problem(&self, settings: &AssetSettings) -> Option<String> {
        self.lacks(settings).map(|lacks| format!("{lacks}."))
    }

    fn lacks(&self, settings: &AssetSettings) -> Option<String> {
        let filter = self.filter();
        if filter.conditions.is_empty() {
            return Some("Add a condition".into());
        }
        if let Some(problem) = filter.conditions.iter().find_map(Condition::problem) {
            return Some(problem);
        }
        if filter.name.is_empty() {
            return Some("Give it a name".into());
        }
        let taken = settings.named(&filter.name);
        let own = self.original.as_ref().map(|o| &o.name);
        taken
            .filter(|t| Some(&t.name) != own)
            .map(|t| format!("There's a filter called {} already", t.name))
    }
}

impl Line {
    /// Compare something else: what it was compared with says nothing then.
    pub fn set_what(&mut self, what: What) {
        if self.condition.what != what {
            self.condition = blank(what);
            self.category.clear();
        }
    }

    pub fn set_category(&mut self, category: String) {
        if self.category != category {
            self.category = category;
            self.condition.value.clear();
        }
    }
}

fn blank(what: What) -> Condition {
    Condition::new(what, what.hows()[0], "")
}

/// The category a group is in.
fn category_of(group: &str) -> Option<&'static str> {
    let kinds = eve_data::kinds();
    let has = |groups: &std::collections::BTreeSet<&str>| {
        groups.iter().any(|g| g.eq_ignore_ascii_case(group))
    };
    kinds
        .iter()
        .find(|(_, groups)| has(groups))
        .map(|(c, _)| *c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::filter::How;

    fn named(name: &str) -> Filter {
        let settings = AssetSettings::default();
        settings.named(name).unwrap().clone()
    }

    #[test]
    fn says_what_is_missing() {
        let settings = AssetSettings::default();
        let mut draft = Draft::default();
        let problem = |d: &Draft| d.problem(&settings).unwrap_or_default();
        assert!(!draft.is_changed());
        assert_eq!(problem(&draft), "Add a condition.");
        let id = draft.add(What::Group);
        assert!(draft.is_changed());
        assert_eq!(problem(&draft), "Pick a group.");
        draft.line(id).unwrap().set_category("Asteroid".into());
        assert_eq!(problem(&draft), "Pick a group.");
        draft.line(id).unwrap().condition.value = "Ice".into();
        let value = draft.add(What::Value);
        assert_eq!(problem(&draft), "Type a number for Est. Value.");
        draft.line(value).unwrap().condition.value = "1.5x".into();
        assert_eq!(problem(&draft), "“1.5x” isn't a number.");
        draft.remove(value);
        let packaged = draft.add(What::Packaged);
        assert_eq!(problem(&draft), "Pick yes or no.");
        draft.remove(packaged);
        assert_eq!(problem(&draft), "Give it a name.");
        draft.name = " ships ".into();
        assert_eq!(problem(&draft), "There's a filter called Ships already.");
        draft.name = "Ice".into();
        assert_eq!(draft.problem(&settings), None);
    }

    #[test]
    fn one_that_is_there_is_opened_as_it_is() {
        let settings = AssetSettings::default();
        let ore = named("Ore and Minerals");
        let mut draft = Draft::change(&ore);
        assert!(!draft.is_changed() && !draft.is_new());
        assert_eq!(draft.lines[1].category, "Material");
        assert_eq!(draft.problem(&settings), None);
        assert_eq!(draft.filter(), ore);
        // Its own name, in another case.
        draft.name = "ore and minerals".into();
        assert!(draft.is_changed() && draft.problem(&settings).is_none());
        draft.name = "Ships".into();
        assert!(draft.problem(&settings).is_some());
    }

    #[test]
    fn a_new_one_is_on_and_another_stays_as_it_was() {
        assert!(Draft::default().filter().on);
        for on in [true, false] {
            let mut ships = named("Ships");
            ships.on = on;
            let mut draft = Draft::change(&ships);
            assert!(!draft.is_changed());
            draft.name = "Hulls".into();
            assert_eq!(draft.filter().on, on);
        }
    }

    #[test]
    fn another_comparison_starts_over() {
        let mut draft = Draft::change(&named("Ore and Minerals"));
        let id = draft.lines[1].id;
        let line = draft.line(id).unwrap();
        line.set_category("Material".into());
        assert_eq!(line.condition.value, "Mineral", "it's the same");
        line.set_category("Ship".into());
        assert_eq!(line.condition.value, "");
        line.set_what(What::Jumps);
        assert_eq!(
            (line.condition.how, line.category.as_str()),
            (How::Within, "")
        );
    }
}
