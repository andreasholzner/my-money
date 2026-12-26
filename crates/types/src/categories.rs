//! The categories as a tree (US-14, US-43): each at the top or under
//! another, to any depth, as the server reads them and the screens show
//! them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Language;

/// One category: where it is and its two names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    /// Its id in the ledger.
    pub id: i64,
    /// The category it is under; `None` at the top.
    pub parent_id: Option<i64>,
    /// Its own German name.
    pub name_de: String,
    /// Its own Norwegian name.
    pub name_no: String,
}

impl Category {
    /// Its own name in `language`.
    pub fn name(&self, language: Language) -> &str {
        match language {
            Language::German => &self.name_de,
            Language::Norwegian => &self.name_no,
        }
    }
}

/// Every category, as a tree.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Vec<Category>", into = "Vec<Category>")]
pub struct Categories {
    by_id: BTreeMap<i64, Category>,
}

impl From<Vec<Category>> for Categories {
    /// The tree of `rows`, from the top down: a category never reached from
    /// the top, as one in a loop, is not in it.
    fn from(rows: Vec<Category>) -> Categories {
        let mut under: BTreeMap<Option<i64>, Vec<Category>> = BTreeMap::new();
        for category in rows {
            under.entry(category.parent_id).or_default().push(category);
        }
        let mut by_id = BTreeMap::new();
        let mut todo: Vec<Category> = under.remove(&None).unwrap_or_default();
        while let Some(category) = todo.pop() {
            todo.extend(under.remove(&Some(category.id)).unwrap_or_default());
            by_id.insert(category.id, category);
        }
        Categories { by_id }
    }
}

impl From<Categories> for Vec<Category> {
    fn from(categories: Categories) -> Vec<Category> {
        categories.by_id.into_values().collect()
    }
}

impl Categories {
    /// Whether `id` is a category of the tree.
    pub fn contains(&self, id: i64) -> bool {
        self.by_id.contains_key(&id)
    }

    /// The category `id`, if it is one of the tree.
    pub fn get(&self, id: i64) -> Option<&Category> {
        self.by_id.get(&id)
    }

    /// Whether there are no categories.
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// Whether any category is right under `id`: then it is neither merged
    /// nor deleted.
    pub fn has_subcategories(&self, id: i64) -> bool {
        self.children(Some(id)).next().is_some()
    }

    /// The category at the top above `id`, or `id` at the top itself;
    /// `None` for no such category.
    pub fn top(&self, id: i64) -> Option<i64> {
        self.up_from(id).last().map(|c| c.id)
    }

    /// `id` and every category below it, at every level, each before
    /// those under it; `None` for no such category.
    pub fn under(&self, id: i64) -> Option<Vec<i64>> {
        self.contains(id).then(|| {
            let mut found = vec![id];
            let mut at = 0;
            while let Some(&parent) = found.get(at) {
                found.extend(self.children(Some(parent)).map(|c| c.id));
                at += 1;
            }
            found
        })
    }

    /// Whether `id` is `of` or one of the categories below it.
    pub fn is_under(&self, id: i64, of: i64) -> bool {
        self.up_from(id).any(|c| c.id == of)
    }

    /// The category `id` and each above it, up to the top; none for no
    /// such category.
    fn up_from(&self, id: i64) -> impl Iterator<Item = &Category> {
        let mut at = self.by_id.get(&id);
        std::iter::from_fn(move || {
            let category = at?;
            at = category.parent_id.and_then(|up| self.by_id.get(&up));
            Some(category)
        })
    }

    /// The categories right under `parent`, `None` for the top, by id.
    pub fn children(&self, parent: Option<i64>) -> impl DoubleEndedIterator<Item = &Category> {
        self.by_id.values().filter(move |c| c.parent_id == parent)
    }

    /// Every category from the top, each with its depth (0 at the top) and
    /// followed by those under it; by name in `language` whatever its case,
    /// then by id.
    pub fn walk(&self, language: Language) -> impl Iterator<Item = (usize, &Category)> {
        let by_name = move |parent: Option<i64>| {
            let mut children: Vec<&Category> = self.children(parent).collect();
            children.sort_by_cached_key(|c| (c.name(language).to_lowercase(), c.id));
            children
        };
        let mut todo: Vec<(usize, &Category)> =
            by_name(None).into_iter().rev().map(|c| (0, c)).collect();
        std::iter::from_fn(move || {
            let (depth, category) = todo.pop()?;
            todo.extend(
                by_name(Some(category.id))
                    .into_iter()
                    .rev()
                    .map(|c| (depth + 1, c)),
            );
            Some((depth, category))
        })
    }

    /// Its names from the top down, in `language`; none for no such
    /// category.
    pub fn names(&self, id: i64, language: Language) -> Vec<&str> {
        let mut names: Vec<&str> = self.up_from(id).map(|c| c.name(language)).collect();
        names.reverse();
        names
    }

    /// `Parent › Name` at any depth, in `language`; empty for no such
    /// category.
    pub fn path(&self, id: i64, language: Language) -> String {
        self.names(id, language).join(" › ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn category(id: i64, parent_id: Option<i64>, de: &str, no: &str) -> Category {
        Category {
            id,
            parent_id,
            name_de: de.into(),
            name_no: no.into(),
        }
    }

    /// Haushalt › Lebensmittel › Bio, and Gehalt beside Haushalt.
    fn household() -> Categories {
        Categories::from(vec![
            category(3, Some(2), "Bio", "Økologisk"),
            category(1, None, "Haushalt", "Husholdning"),
            category(2, Some(1), "Lebensmittel", "Dagligvarer"),
            category(4, None, "Gehalt", "Lønn"),
        ])
    }

    #[test]
    fn a_category_is_named_from_the_top_down_in_either_language() {
        let tree = household();
        assert_eq!(
            tree.path(3, Language::German),
            "Haushalt › Lebensmittel › Bio"
        );
        assert_eq!(
            tree.path(3, Language::Norwegian),
            "Husholdning › Dagligvarer › Økologisk"
        );
        assert_eq!(
            tree.names(3, Language::German),
            ["Haushalt", "Lebensmittel", "Bio"]
        );
        assert_eq!(tree.names(9, Language::Norwegian), Vec::<&str>::new());
        assert_eq!(tree.path(4, Language::German), "Gehalt");
        assert_eq!(tree.path(9, Language::German), "");
    }

    #[test]
    fn a_category_in_a_loop_is_not_reached_from_the_top_and_not_in_the_tree() {
        let mut rows: Vec<Category> = household().into();
        rows.push(category(5, Some(6), "Kreis", "Sirkel"));
        rows.push(category(6, Some(5), "Runde", "Runde"));
        rows.push(category(7, Some(99), "Verwaist", "Foreldreløs"));
        let tree = Categories::from(rows);
        for id in [5, 6, 7] {
            assert!(!tree.contains(id));
            assert_eq!(tree.path(id, Language::German), "");
        }
        assert!(tree.contains(3));
    }

    #[test]
    fn a_categorys_top_is_the_one_at_the_top_above_it_or_itself() {
        let tree = household();
        assert_eq!(tree.top(3), Some(1));
        assert_eq!(tree.top(2), Some(1));
        assert_eq!(tree.top(1), Some(1));
        assert_eq!(tree.top(4), Some(4));
        assert_eq!(tree.top(9), None);
    }

    #[test]
    fn under_a_category_are_itself_and_every_category_below_it() {
        let tree = household();
        assert_eq!(tree.under(1), Some(vec![1, 2, 3]));
        assert_eq!(tree.under(2), Some(vec![2, 3]));
        assert_eq!(tree.under(4), Some(vec![4]));
        assert_eq!(tree.under(9), None);

        assert!(tree.is_under(3, 1));
        assert!(tree.is_under(1, 1));
        assert!(!tree.is_under(1, 3));
        assert!(!tree.is_under(4, 1));
        assert!(!tree.is_under(9, 1));
    }

    #[test]
    fn the_walk_goes_from_the_top_each_followed_by_its_own_by_name_whatever_its_case() {
        let mut rows: Vec<Category> = household().into();
        rows.push(category(5, Some(1), "auto", "bil"));
        let tree = Categories::from(rows);
        let walk = |language| -> Vec<(usize, &str)> {
            tree.walk(language)
                .map(|(depth, c)| (depth, c.name(language)))
                .collect()
        };
        assert_eq!(
            walk(Language::German),
            [
                (0, "Gehalt"),
                (0, "Haushalt"),
                (1, "auto"),
                (1, "Lebensmittel"),
                (2, "Bio"),
            ]
        );
        assert_eq!(
            walk(Language::Norwegian),
            [
                (0, "Husholdning"),
                (1, "bil"),
                (1, "Dagligvarer"),
                (2, "Økologisk"),
                (0, "Lønn"),
            ]
        );
    }

    #[test]
    fn the_tree_is_sent_as_its_categories_and_read_back_the_same() {
        let tree = household();
        let json = serde_json::to_value(&tree).unwrap();
        assert_eq!(
            json[0],
            serde_json::json!({"id": 1, "parent_id": null, "name_de": "Haushalt", "name_no": "Husholdning"})
        );
        assert_eq!(json.as_array().map(Vec::len), Some(4));
        assert_eq!(serde_json::from_value::<Categories>(json).unwrap(), tree);
    }

    #[test]
    fn a_category_is_found_by_its_id_and_knows_whether_any_are_under_it() {
        let tree = household();
        assert_eq!(
            tree.get(2).map(|c| c.name_de.as_str()),
            Some("Lebensmittel")
        );
        assert_eq!(tree.get(9), None);
        assert!(tree.has_subcategories(2));
        assert!(!tree.has_subcategories(3));
        assert!(!tree.is_empty());
        assert!(Categories::default().is_empty());
    }
}
