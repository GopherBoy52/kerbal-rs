//! Part-list model for the browser: display order, search and duplicate marks.
//! Pure data, no Bevy, so it's unit-tested headless.

use std::collections::HashSet;

use gamedata::PartInfo;

/// Indices into a part slice, prepared once at startup.
pub struct PartIndex {
    /// Every part, sorted by title (case-insensitive), then name, then source.
    order: Vec<usize>,
    /// Lowercased "name title manufacturer" per part, same indexing as the slice.
    haystacks: Vec<String>,
    /// Names defined more than once. Lookup only.
    duplicate_names: HashSet<String>,
}

impl PartIndex {
    pub fn new(parts: &[PartInfo], duplicate_names: &[String]) -> Self {
        let mut order: Vec<usize> = (0..parts.len()).collect();
        order.sort_by(|&a, &b| {
            let (pa, pb) = (&parts[a], &parts[b]);
            pa.title
                .to_lowercase()
                .cmp(&pb.title.to_lowercase())
                .then_with(|| pa.name.cmp(&pb.name))
                .then_with(|| pa.source.cmp(&pb.source))
        });
        let haystacks = parts
            .iter()
            .map(|p| {
                let mfr = p.manufacturer.as_deref().unwrap_or_default();
                format!("{} {} {}", p.name, p.title, mfr).to_lowercase()
            })
            .collect();
        Self {
            order,
            haystacks,
            duplicate_names: duplicate_names.iter().cloned().collect(),
        }
    }

    /// Parts matching `query`, in display order. Every whitespace-separated term
    /// must appear (case-insensitive) in the name, title or manufacturer.
    /// An empty query matches everything.
    pub fn filter(&self, query: &str) -> Vec<usize> {
        let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        self.order
            .iter()
            .copied()
            .filter(|&i| terms.iter().all(|t| self.haystacks[i].contains(t.as_str())))
            .collect()
    }

    pub fn is_duplicate(&self, part: &PartInfo) -> bool {
        self.duplicate_names.contains(&part.name)
    }
}

/// Every definition sharing `part`'s exact name, in load order (slice order).
pub fn definitions_of<'a>(parts: &'a [PartInfo], part: &PartInfo) -> Vec<&'a PartInfo> {
    parts.iter().filter(|p| p.name == part.name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(name: &str, title: &str, mfr: Option<&str>, source: &str) -> PartInfo {
        PartInfo {
            name: name.into(),
            title: title.into(),
            manufacturer: mfr.map(Into::into),
            category: None,
            mass_t: None,
            cost: None,
            tech_required: None,
            source: source.into(),
            models: Vec::new(),
            modules: Vec::new(),
        }
    }

    fn sample() -> Vec<PartInfo> {
        vec![
            part("tankB", "fuel tank", Some("Acme"), "A/b.cfg"),
            part("pod", "Command Pod", Some("Zenith"), "A/pod.cfg"),
            part("tankA", "Fuel Tank", None, "A/a.cfg"),
            part("pod", "Command Pod", Some("Zenith"), "Old/pod.cfg"),
        ]
    }

    #[test]
    fn empty_query_lists_all_sorted_by_title_then_name_then_source() {
        let parts = sample();
        let idx = PartIndex::new(&parts, &[]);
        // "Command Pod" x2 (by source), then "fuel tank"/"Fuel Tank" tie broken by name.
        assert_eq!(idx.filter(""), [1, 3, 2, 0]);
        assert_eq!(idx.filter("   "), [1, 3, 2, 0]);
    }

    #[test]
    fn every_term_must_match_name_title_or_manufacturer() {
        let parts = sample();
        let idx = PartIndex::new(&parts, &[]);
        assert_eq!(idx.filter("TANK"), [2, 0], "case-insensitive");
        assert_eq!(idx.filter("acme"), [0], "manufacturer");
        assert_eq!(idx.filter("tank acme"), [0], "all terms required");
        assert_eq!(idx.filter("tanka"), [2], "name");
        assert!(idx.filter("tank zenith").is_empty());
    }

    #[test]
    fn duplicates_are_marked_and_all_definitions_found_in_load_order() {
        let parts = sample();
        let idx = PartIndex::new(&parts, &["pod".to_string()]);
        assert!(idx.is_duplicate(&parts[1]));
        assert!(idx.is_duplicate(&parts[3]));
        assert!(!idx.is_duplicate(&parts[0]));

        let sources: Vec<_> = definitions_of(&parts, &parts[3])
            .iter()
            .map(|p| p.source.as_str())
            .collect();
        assert_eq!(sources, ["A/pod.cfg", "Old/pod.cfg"]);
    }
}
