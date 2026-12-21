//! The mapping of KMyMoney's categories onto the app's (US-15): one file
//! the conversion command drafts from the KMyMoney file and the owner then
//! edits. KMyMoney has a German and a Norwegian category tree; the app one
//! set of categories, each with a German and a Norwegian name (US-14).

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{anyhow, bail};
use serde::Deserialize;

use crate::history::{Category, LAST_DAY};
use crate::kmymoney::{self, AccountKind};

/// The mapping, read and checked: every category keeps the rules of US-14,
/// and every KMyMoney category is mapped at most once.
#[derive(Debug)]
pub struct Mapping {
    /// Each after its parent.
    categories: Vec<Category>,
    by_kmymoney: HashMap<String, usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MappingFile {
    #[serde(default)]
    category: Vec<MappedCategory>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MappedCategory {
    de: String,
    no: String,
    /// The parent's German names from the top down, `Wohnen:Nebenkosten`;
    /// of a top-level one, its German name alone.
    parent: Option<String>,
    /// The KMyMoney categories, as `Group:Category:Subcategory`, that become
    /// this one.
    #[serde(default)]
    kmymoney: Vec<String>,
}

impl Mapping {
    pub fn parse(text: &str) -> anyhow::Result<Mapping> {
        let file: MappingFile = toml::from_str(text)?;
        // Each listed after its parent, else in the file's order: a pass
        // takes those whose parent was taken before, until none is left.
        let mut positions: HashMap<String, usize> = HashMap::new();
        let mut ordered: Vec<(&MappedCategory, Option<usize>)> = Vec::new();
        let mut left: Vec<&MappedCategory> = file.category.iter().collect();
        while !left.is_empty() {
            let before = left.len();
            left.retain(|mapped| {
                let parent = match &mapped.parent {
                    None => None,
                    Some(parent) => match positions.get(parent) {
                        Some(position) => Some(*position),
                        None => return true,
                    },
                };
                let path = match &mapped.parent {
                    None => mapped.de.clone(),
                    Some(parent) => format!("{parent}:{}", mapped.de),
                };
                positions.entry(path).or_insert(ordered.len());
                ordered.push((mapped, parent));
                false
            });
            if left.len() == before {
                let mapped = left[0];
                bail!(
                    "{:?} is under {:?}, which is no category",
                    mapped.de,
                    mapped.parent.as_deref().unwrap_or_default()
                );
            }
        }
        let mut categories = Vec::new();
        let mut by_kmymoney = HashMap::new();
        let mut names_de = HashSet::new();
        let mut names_no = HashSet::new();
        for (mapped, parent) in ordered {
            if mapped.de.trim().is_empty() {
                bail!("the category {:?} has no German name", mapped.no);
            }
            if mapped.no.trim().is_empty() {
                bail!("the category {:?} has no Norwegian name", mapped.de);
            }
            if !names_de.insert((parent, mapped.de.as_str())) {
                bail!("the German name {:?} twice in one place", mapped.de);
            }
            if !names_no.insert((parent, mapped.no.as_str())) {
                bail!("the Norwegian name {:?} twice in one place", mapped.no);
            }
            for kmymoney in &mapped.kmymoney {
                if by_kmymoney
                    .insert(kmymoney.clone(), categories.len())
                    .is_some()
                {
                    bail!("the KMyMoney category {kmymoney:?} is mapped twice");
                }
            }
            categories.push(Category {
                name_de: mapped.de.clone(),
                name_no: mapped.no.clone(),
                parent,
            });
        }
        Ok(Mapping {
            categories,
            by_kmymoney,
        })
    }

    /// The categories, for the converted history.
    pub fn categories(&self) -> &[Category] {
        &self.categories
    }

    /// The position of the category the KMyMoney category `path` becomes.
    pub fn category_of(&self, path: &str) -> Option<usize> {
        self.by_kmymoney.get(path).copied()
    }

    /// Every KMyMoney category the mapping names.
    pub fn kmymoney_categories(&self) -> impl Iterator<Item = &str> {
        self.by_kmymoney.keys().map(String::as_str)
    }

    /// The category's name as the figures report it: `Parent:Name`, its
    /// German names from the top down.
    pub fn name(&self, category: usize) -> String {
        let mut names = Vec::new();
        let mut at = Some(category);
        // Parents come before their children: no loop.
        while let Some(category) = at.map(|at| &self.categories[at]) {
            names.push(category.name_de.as_str());
            at = category.parent;
        }
        names.reverse();
        crate::history::category_name(names)
    }
}

/// The path of a KMyMoney category, `Group:Category:Subcategory`, below
/// KMyMoney's top account for income or expenses.
pub fn kmymoney_path(file: &kmymoney::File, id: &str) -> anyhow::Result<String> {
    let accounts: HashMap<&str, &kmymoney::Account> =
        file.accounts.iter().map(|a| (a.id.as_str(), a)).collect();
    let mut names = Vec::new();
    let mut at = id;
    loop {
        let account = accounts
            .get(at)
            .ok_or_else(|| anyhow!("the category {at} is not in the file"))?;
        if account.kind == AccountKind::Top {
            break;
        }
        names.push(account.name.as_str());
        match &account.parent {
            Some(parent) => at = parent,
            None => break,
        }
    }
    names.reverse();
    Ok(names.join(":"))
}

/// The paths of the KMyMoney categories used by a transaction up to the
/// cutover: those the mapping must map.
pub fn used_categories(file: &kmymoney::File) -> anyhow::Result<Vec<String>> {
    let categories: HashSet<&str> = file
        .accounts
        .iter()
        .filter(|a| matches!(a.kind, AccountKind::Income | AccountKind::Expense))
        .map(|a| a.id.as_str())
        .collect();
    let used: HashSet<&str> = file
        .transactions
        .iter()
        .filter(|t| t.date.as_str() <= LAST_DAY)
        .flat_map(|t| &t.splits)
        .map(|s| s.account.as_str())
        .filter(|a| categories.contains(a))
        .collect();
    let mut paths = used
        .into_iter()
        .map(|id| kmymoney_path(file, id))
        .collect::<anyhow::Result<Vec<_>>>()?;
    paths.sort();
    Ok(paths)
}

/// What a drafted mapping starts with.
pub const HEADER: &str = "\
# The mapping of KMyMoney's categories onto the app's (US-15), drafted by
# `my-money-convert draft` from the categories that transactions up to the
# cutover use. Change it and convert again, until the app is used for real.
#
# Every category has a German name (`de`) and a Norwegian one (`no`). A
# category is either top-level or under another (`parent`, its German names
# from the top down: \"Wohnen:Nebenkosten\"), at any depth. `kmymoney`
# lists the KMyMoney categories that become this one; each may be listed
# once. Where the draft could not pair the German and the Norwegian tree, it
# copied the name over and marked it \"not paired: check\".
";

/// A new category the draft proposes.
#[derive(Default)]
struct Proposal {
    no: String,
    paired: bool,
    kmymoney: Vec<String>,
}

/// Drafts the mapping from the categories used up to the cutover, pairing
/// KMyMoney's German and Norwegian trees by the words of its category
/// templates. Below the top group, a category becomes top-level, and a
/// deeper one stays as deep under the categories it is under.
pub fn draft(file: &kmymoney::File) -> anyhow::Result<String> {
    // Keyed by (German parent path, German name); top-level under "".
    let mut proposals: BTreeMap<(String, String), Proposal> = BTreeMap::new();
    let paths = used_categories(file)?;
    for path in &paths {
        let segments: Vec<&str> = path.split(':').collect();
        let german = !NORWEGIAN_GROUPS.contains(&segments[0]);
        let names = &segments[if segments.len() > 1 { 1 } else { 0 }..];
        let mut parent = String::new();
        for (level, name) in names.iter().enumerate() {
            let (de, no, paired) = bilingual(name, german);
            let entry = proposals.entry((parent.clone(), de.clone())).or_default();
            if entry.no.is_empty() || (!entry.paired && paired) {
                entry.no = no;
                entry.paired = paired;
            }
            if level + 1 == names.len() {
                entry.kmymoney.push(path.clone());
            }
            parent = if parent.is_empty() {
                de
            } else {
                format!("{parent}:{de}")
            };
        }
    }

    let mut text = String::from(HEADER);
    write_under(&mut text, &proposals, "");
    Ok(text)
}

/// Writes the proposals under the parent path `parent`, each followed by
/// its own.
fn write_under(text: &mut String, proposals: &BTreeMap<(String, String), Proposal>, parent: &str) {
    for ((_, de), proposal) in proposals.iter().filter(|((p, _), _)| p == parent) {
        write_proposal(text, parent, de, proposal);
        let path = if parent.is_empty() {
            de.clone()
        } else {
            format!("{parent}:{de}")
        };
        write_under(text, proposals, &path);
    }
}

fn write_proposal(text: &mut String, parent: &str, de: &str, proposal: &Proposal) {
    let quote = |s: &str| toml::Value::String(s.to_string()).to_string();
    text.push_str("\n[[category]]\n");
    text.push_str(&format!("de = {}\n", quote(de)));
    text.push_str(&format!("no = {}", quote(&proposal.no)));
    text.push_str(if proposal.paired {
        "\n"
    } else {
        " # not paired: check\n"
    });
    if !parent.is_empty() {
        text.push_str(&format!("parent = {}\n", quote(parent)));
    }
    if !proposal.kmymoney.is_empty() {
        let mut kmymoney = proposal.kmymoney.clone();
        kmymoney.sort();
        let listed: Vec<String> = kmymoney.iter().map(|k| quote(k)).collect();
        text.push_str(&format!("kmymoney = [{}]\n", listed.join(", ")));
    }
}

/// The German and Norwegian names of a KMyMoney category's `name`, from the
/// German or the Norwegian tree, and whether the other was found.
fn bilingual(name: &str, german: bool) -> (String, String, bool) {
    let other = if german {
        WORDS.iter().find(|(de, _)| *de == name).map(|(_, no)| *no)
    } else {
        WORDS.iter().find(|(_, no)| *no == name).map(|(de, _)| *de)
    };
    let paired = other.is_some();
    let other = other.unwrap_or(name).to_string();
    if german {
        (name.to_string(), other, paired)
    } else {
        (other, name.to_string(), paired)
    }
}

/// The top groups of KMyMoney's Norwegian category tree; any other is taken
/// as German.
const NORWEGIAN_GROUPS: [&str; 4] = ["Utgifter", "Utgift", "Inntekt", "Inntekter"];

/// German and Norwegian names of the same category in KMyMoney's category
/// templates, the first of a name winning.
const WORDS: &[(&str, &str)] = &[
    ("Abfall", "Søppel"),
    ("Abonnements", "Abonnementer"),
    ("Ausgehen", "Gå ut"),
    ("Ausrüstung", "Utstyr"),
    ("Auto", "Bil"),
    ("Bankgebühren", "Bankgebyrer"),
    ("Bargeld", "Kontanter"),
    ("Benzin", "Drivstoff"),
    ("Berufsunfähigkeit", "Uføre"),
    ("Betriebskosten", "Drift"),
    ("Bildung", "Utdannelse"),
    ("Bücher", "Bøker"),
    ("Büroartikel", "Kontor"),
    ("Computer", "Data"),
    ("Dienstreise", "Forretningsreise"),
    ("Einkommenssteuer", "Inntekt"),
    ("Fahrkarten", "Billetter"),
    ("Fahrrad", "Sykkel"),
    ("Fahrtkosten", "Reisekostnader"),
    ("Fernsehen", "TV"),
    ("Gehalt", "Lønn"),
    ("Geschenke", "Gaver"),
    ("Hardware", "Maskinvare"),
    ("Haushalt", "Husstand"),
    ("Hausrat", "Innbo"),
    ("Hobbies", "Hobbyer"),
    ("Kapitalerträge", "Kapitalgevinster"),
    ("Kleidung", "Klær"),
    ("Krankenversicherung", "Helse"),
    ("Lebensmittel", "Matvarer"),
    ("Lesen", "Lesing"),
    ("Medikamente", "Medisiner"),
    ("Miete", "Leie"),
    ("Musik/Kino", "Musikk/Kino"),
    ("Nebenkosten", "Ekstra kostnader"),
    ("Online-Dienste", "Online"),
    ("Photographie", "Fotografering"),
    ("Reisekostenerstattung", "Reiseutgiftsrefusjon"),
    ("Reisen", "Ferie"),
    ("Software", "Programvare"),
    ("Sonstiges", "Diverse"),
    ("Sonstige", "Diverse"),
    ("Spenden", "Donasjoner"),
    ("Sport", "Sport"),
    ("Steuererstattung", "Skatterefusjon"),
    ("Steuern", "Skatt"),
    ("Strom", "Strøm"),
    ("Studium", "Kurs"),
    ("Telefon", "Telefon"),
    ("Telekommunikation", "Kommunikasjon"),
    ("Umzug", "Flytting"),
    ("Unterhaltung", "Underholdning"),
    ("Verkauf", "Salg"),
    ("Versicherungen", "Forsikringer"),
    ("Wasser", "Vann"),
    ("Wohnen", "Bolig"),
    ("Zeitschriften", "Magasiner"),
    ("Zeitungen", "Aviser"),
    ("Zinsen", "Renter"),
    ("Zulagen", "Goder"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kmymoney;

    fn file() -> kmymoney::File {
        kmymoney::File::parse(include_bytes!("../testdata/history.kmy")).unwrap()
    }

    #[test]
    fn the_draft_pairs_the_german_and_norwegian_trees_and_marks_what_it_could_not() {
        let draft = draft(&file()).unwrap();

        assert_eq!(
            draft,
            format!(
                "{HEADER}
[[category]]
de = \"Garten\"
no = \"Garten\" # not paired: check
kmymoney = [\"Aufwendungen:Garten\"]

[[category]]
de = \"Gehalt\"
no = \"Lønn\"
kmymoney = [\"Einkommen:Gehalt\"]

[[category]]
de = \"Kapitalerträge\"
no = \"Kapitalgevinster\"

[[category]]
de = \"Weltfonds\"
no = \"Weltfonds\" # not paired: check
parent = \"Kapitalerträge\"
kmymoney = [\"Erträge:Kapitalerträge:Weltfonds\"]

[[category]]
de = \"Lebensmittel\"
no = \"Matvarer\"
kmymoney = [\"Aufwendungen:Lebensmittel\", \"Utgifter:Matvarer\"]

[[category]]
de = \"Sonstiges\"
no = \"Diverse\"

[[category]]
de = \"Bankgebühren\"
no = \"Bankgebyrer\"
parent = \"Sonstiges\"
kmymoney = [\"Aufwendungen:Sonstiges:Bankgebühren\", \"Utgifter:Diverse:Bankgebyrer\"]

[[category]]
de = \"Wohnen\"
no = \"Bolig\"

[[category]]
de = \"Nebenkosten\"
no = \"Ekstra kostnader\"
parent = \"Wohnen\"

[[category]]
de = \"Strom\"
no = \"Strøm\"
parent = \"Wohnen:Nebenkosten\"
kmymoney = [\"Aufwendungen:Wohnen:Nebenkosten:Strom\"]
"
            )
        );
    }

    #[test]
    fn the_draft_reads_back_as_a_mapping() {
        let mapping = Mapping::parse(&draft(&file()).unwrap()).unwrap();

        assert_eq!(
            mapping.category_of("Utgifter:Diverse:Bankgebyrer"),
            mapping.category_of("Aufwendungen:Sonstiges:Bankgebühren")
        );
        let strom = mapping
            .category_of("Aufwendungen:Wohnen:Nebenkosten:Strom")
            .unwrap();
        assert_eq!(mapping.name(strom), "Wohnen:Nebenkosten:Strom");
        assert_eq!(mapping.category_of("Utgifter:Klær"), None);
    }

    #[test]
    fn a_category_is_under_its_parents_path_at_any_depth_listed_in_any_order() {
        let mapping = Mapping::parse(
            "[[category]]\nde = \"Strom\"\nno = \"Strøm\"\nparent = \"Wohnen:Nebenkosten\"\n\
             kmymoney = [\"A:Strom\"]\n\
             [[category]]\nde = \"Nebenkosten\"\nno = \"Ekstra\"\nparent = \"Wohnen\"\n\
             [[category]]\nde = \"Wohnen\"\nno = \"Bolig\"\n\
             [[category]]\nde = \"Nebenkosten\"\nno = \"Ekstra\"\nparent = \"Auto\"\n\
             kmymoney = [\"A:Auto\"]\n\
             [[category]]\nde = \"Auto\"\nno = \"Bil\"\n",
        )
        .unwrap();

        let strom = mapping.category_of("A:Strom").unwrap();
        assert_eq!(mapping.name(strom), "Wohnen:Nebenkosten:Strom");
        let auto = mapping.category_of("A:Auto").unwrap();
        assert_eq!(mapping.name(auto), "Auto:Nebenkosten");
        // Each listed after its parent, for the converted history.
        for (position, category) in mapping.categories().iter().enumerate() {
            assert!(category.parent.is_none_or(|parent| parent < position));
        }
    }

    #[test]
    fn a_mapping_that_breaks_the_rules_is_refused_with_the_reason() {
        for (text, reason) in [
            ("[[category]]\nde = \"Haus\"\nno = \"\"\n", "Norwegian name"),
            ("[[category]]\nde = \" \"\nno = \"Hus\"\n", "German name"),
            (
                "[[category]]\nde = \"Strom\"\nno = \"Strøm\"\nparent = \"Wohnen\"\n",
                "Wohnen",
            ),
            // Deeper down, a parent is named by its path from the top.
            (
                "[[category]]\nde = \"A\"\nno = \"A\"\n\
                 [[category]]\nde = \"B\"\nno = \"B\"\nparent = \"A\"\n\
                 [[category]]\nde = \"C\"\nno = \"C\"\nparent = \"B\"\n",
                "\"B\", which is no category",
            ),
            (
                "[[category]]\nde = \"A\"\nno = \"A\"\nparent = \"B\"\n\
                 [[category]]\nde = \"B\"\nno = \"B\"\nparent = \"A\"\n",
                "which is no category",
            ),
            (
                "[[category]]\nde = \"A\"\nno = \"A\"\nkmymoney = [\"X:Y\"]\n\
                 [[category]]\nde = \"B\"\nno = \"B\"\nkmymoney = [\"X:Y\"]\n",
                "X:Y",
            ),
            (
                "[[category]]\nde = \"A\"\nno = \"A\"\n\
                 [[category]]\nde = \"A\"\nno = \"B\"\n",
                "\"A\" twice",
            ),
            (
                "[[category]]\nde = \"A\"\nno = \"A\"\n\
                 [[category]]\nde = \"B\"\nno = \"A\"\n",
                "\"A\" twice",
            ),
            (
                "[[category]]\nde = \"A\"\nno = \"A\"\nnorsk = \"B\"\n",
                "norsk",
            ),
        ] {
            let error = Mapping::parse(text).expect_err(text).to_string();
            assert!(error.contains(reason), "{text}: {error}");
        }
    }
}
