//! Recommends where entries belong, from `(event) [circle (author, author)] Work`.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use unicode_normalization::UnicodeNormalization;

use crate::library::{Entry, Library, Title};

const LIMIT: usize = 5;

/// A recommended destination and why it is one.
pub struct Destination<'a> {
    pub title: &'a Title,
    pub reason: String,
}

pub struct Suggestions<'a> {
    /// The best first.
    pub destinations: Vec<Destination<'a>>,
    /// Name for a new folder, if none is named after the author or circle yet.
    pub new_folder: Option<String>,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Reason {
    Author,
    Circle,
    /// How many other entries of this author are there, most first.
    OtherEntries(Reverse<usize>, String),
}

/// Recommend destinations for `entries` of `source`; `whole` if that is all of it.
pub fn suggest<'a>(
    library: &'a Library,
    source: &Title,
    entries: &[&Entry],
    whole: bool,
) -> Suggestions<'a> {
    let titles = library.all_titles();
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    let mut by_author: HashMap<String, HashMap<usize, usize>> = HashMap::new();
    for (index, title) in titles.iter().enumerate() {
        by_name.entry(fold(&title.title)).or_default().push(index);
        for creator in title
            .entries
            .iter()
            .filter_map(|entry| creator(&entry.title))
        {
            for author in names(&creator.authors) {
                *by_author
                    .entry(fold(&author))
                    .or_default()
                    .entry(index)
                    .or_default() += 1;
            }
        }
    }

    let mut found: HashMap<usize, (usize, Reason)> = HashMap::new();
    let mut new_folder = None;
    let mut has_folder = false;
    for creator in entries.iter().filter_map(|entry| creator(&entry.title)) {
        let mut reasons: HashMap<usize, Reason> = HashMap::new();
        let mut add = |index, reason: Reason| {
            let best = reasons.entry(index).or_insert_with(|| reason.clone());
            if reason < *best {
                *best = reason;
            }
        };
        let authors = names(&creator.authors);
        for (names, reason) in [
            (&authors, Reason::Author),
            (&names(&creator.circle), Reason::Circle),
        ] {
            for &index in names
                .iter()
                .filter_map(|name| by_name.get(&fold(name)))
                .flatten()
            {
                add(index, reason.clone());
                has_folder = true;
            }
        }
        for author in &authors {
            for (&index, &count) in by_author.get(&fold(author)).into_iter().flatten() {
                add(index, Reason::OtherEntries(Reverse(count), author.clone()));
            }
        }
        for (index, reason) in reasons {
            let (votes, best) = found.entry(index).or_insert_with(|| (0, reason.clone()));
            *votes += 1;
            if reason < *best {
                *best = reason;
            }
        }
        new_folder.get_or_insert_with(|| {
            let name = if creator.authors.is_empty() {
                &creator.circle
            } else {
                &creator.authors
            };
            split(name).next().unwrap_or(name).to_string()
        });
    }

    let same_name: HashSet<usize> = match by_name.get(&fold(&source.title)) {
        Some(same) if whole => same.iter().copied().collect(),
        _ => HashSet::new(),
    };
    for &index in &same_name {
        found.entry(index).or_insert((0, Reason::Author));
    }
    let mut ranked: Vec<_> = found
        .into_iter()
        .filter(|(index, _)| titles[*index].id != source.id)
        .collect();
    ranked.sort_by_cached_key(|(index, (votes, reason))| {
        (
            !same_name.contains(index),
            Reverse(*votes),
            reason.clone(),
            titles[*index].title.clone(),
        )
    });
    Suggestions {
        destinations: ranked
            .into_iter()
            .take(LIMIT)
            .map(|(index, (_, reason))| Destination {
                title: titles[index],
                reason: if same_name.contains(&index) {
                    "Almost the same name".to_string()
                } else {
                    match reason {
                        Reason::Author => "Named after the author".to_string(),
                        Reason::Circle => "Named after the club".to_string(),
                        Reason::OtherEntries(Reverse(1), author) => {
                            format!("Has an entry by {author}")
                        }
                        Reason::OtherEntries(Reverse(count), author) => {
                            format!("Has {count} entries by {author}")
                        }
                    }
                },
            })
            .collect(),
        new_folder: new_folder.filter(|_| !has_folder),
    }
}

struct Creator {
    circle: String,
    /// Empty if the name has none.
    authors: String,
}

fn creator(file_name: &str) -> Option<Creator> {
    let name: String = file_name.nfkc().collect();
    let mut rest = name.trim();
    while let Some((_, after)) = rest.strip_prefix('(').and_then(|rest| rest.split_once(')')) {
        rest = after.trim_start();
    }
    let (block, _) = rest.strip_prefix('[')?.split_once(']')?;
    let block = block.trim();
    let (circle, authors) = block
        .strip_suffix(')')
        .and_then(|block| block.split_once('('))
        .unwrap_or((block, ""));
    let [circle, authors] = [circle, authors].map(|name| name.trim().to_string());
    (!circle.is_empty() || !authors.is_empty()).then_some(Creator { circle, authors })
}

/// Several people, in a name normalized by `creator`.
fn split(names: &str) -> impl Iterator<Item = &str> {
    names
        .split(['、', ',', '&', '/', '+', '×'])
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

/// All of a name, which may be a folder's, and each person in it.
fn names(text: &str) -> Vec<String> {
    let mut names: Vec<String> = split(text).map(str::to_string).collect();
    if names.len() > 1 {
        names.push(text.to_string());
    }
    names
}

/// Names compare without case, spaces, punctuation, and full or half width.
fn fold(name: &str) -> String {
    let name: String = name.nfkc().collect::<String>().to_lowercase();
    let letters: String = name.chars().filter(|char| char.is_alphanumeric()).collect();
    if letters.is_empty() {
        name
    } else {
        letters
    }
}

#[cfg(test)]
mod tests {
    use super::{creator, fold, names};

    #[test]
    fn creators_are_read_from_the_first_brackets() {
        for (file_name, expected) in [
            (
                "[Circle (Artist)] Work [English]",
                Some(("Circle", "Artist")),
            ),
            ("(C99) [Circle (A、B)] 作品", Some(("Circle", "A、B"))),
            ("(C99) (Extra) [Circle] Work", Some(("Circle", ""))),
            ("［サークル（作者）］作品", Some(("サークル", "作者"))),
            (
                "[Circle (Artist (Alias))] Work",
                Some(("Circle", "Artist (Alias)")),
            ),
            ("Work [English]", None),
            ("[] Work", None),
            ("[Circle Work", None),
            ("", None),
        ] {
            let found = creator(file_name);
            let found = found
                .as_ref()
                .map(|found| (&*found.circle, &*found.authors));
            assert_eq!(found, expected, "{file_name}");
        }
    }

    #[test]
    fn names_compare_by_their_letters() {
        assert_eq!(fold("Ken-1"), fold("ｋｅｎ １"));
        assert_eq!(fold("みゆみゆ。"), fold("みゆみゆ "));
        assert_ne!(fold("ハ"), fold("バ"));
        assert_ne!(fold("!"), fold("?"));
        assert_eq!(names("A、B"), ["A", "B", "A、B"]);
    }
}
