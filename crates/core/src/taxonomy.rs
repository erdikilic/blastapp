//! NCBI taxonomy from taxdump (`nodes.dmp`, `names.dmp`, optional `merged.dmp`).
//!
//! Only the subtree that a run needs (hit taxa + ancestors) is kept and copied into the run
//! database, so reports never depend on the taxdump folder afterwards.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

/// Ranks shown as lineage columns. `superkingdom` and `domain` both map to `Domain`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rank {
    Domain,
    Kingdom,
    Phylum,
    Class,
    Order,
    Family,
    Genus,
    Species,
}

impl Rank {
    pub const ALL: [Rank; 8] = [
        Rank::Domain,
        Rank::Kingdom,
        Rank::Phylum,
        Rank::Class,
        Rank::Order,
        Rank::Family,
        Rank::Genus,
        Rank::Species,
    ];

    pub fn from_ncbi(s: &str) -> Option<Rank> {
        Some(match s {
            "superkingdom" | "domain" => Rank::Domain,
            "kingdom" => Rank::Kingdom,
            "phylum" => Rank::Phylum,
            "class" => Rank::Class,
            "order" => Rank::Order,
            "family" => Rank::Family,
            "genus" => Rank::Genus,
            "species" => Rank::Species,
            _ => return None,
        })
    }

    /// Column name in the `taxonomy` table.
    pub fn column(self) -> &'static str {
        match self {
            Rank::Domain => "domain",
            Rank::Kingdom => "kingdom",
            Rank::Phylum => "phylum",
            Rank::Class => "class",
            Rank::Order => "order",
            Rank::Family => "family",
            Rank::Genus => "genus",
            Rank::Species => "species",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Rank::Domain => "Domain",
            Rank::Kingdom => "Kingdom",
            Rank::Phylum => "Phylum",
            Rank::Class => "Class",
            Rank::Order => "Order",
            Rank::Family => "Family",
            Rank::Genus => "Genus",
            Rank::Species => "Species",
        }
    }

    pub fn parse(s: &str) -> Option<Rank> {
        Rank::ALL
            .into_iter()
            .find(|r| r.column().eq_ignore_ascii_case(s))
    }
}

/// One node with its resolved lineage, as stored in the run database.
#[derive(Debug, Clone, PartialEq)]
pub struct TaxNode {
    pub taxid: u32,
    pub parent: u32,
    pub rank: String,
    pub name: String,
    /// Lineage names indexed like `Rank::ALL`.
    pub lineage: [Option<String>; 8],
}

/// Parent links for a set of taxa. Used for LCA.
#[derive(Debug, Default, Clone)]
pub struct Tree {
    parent: HashMap<u32, u32>,
}

impl Tree {
    pub fn insert(&mut self, taxid: u32, parent: u32) {
        self.parent.insert(taxid, parent);
    }

    pub fn is_empty(&self) -> bool {
        self.parent.is_empty()
    }

    pub fn contains(&self, taxid: u32) -> bool {
        self.parent.contains_key(&taxid)
    }

    /// Path from `taxid` to the root (inclusive). Unknown taxa return just themselves.
    pub fn path(&self, taxid: u32) -> Vec<u32> {
        let mut out = vec![taxid];
        let mut cur = taxid;
        while let Some(&p) = self.parent.get(&cur) {
            if p == cur || out.len() > 200 {
                break;
            }
            out.push(p);
            cur = p;
        }
        out
    }

    /// Lowest common ancestor. Taxid 0 (unknown) is ignored; None if nothing is left.
    pub fn lca(&self, taxa: &[u32]) -> Option<u32> {
        let mut known = taxa.iter().copied().filter(|&t| t != 0);
        let first = known.next()?;
        let mut path = self.path(first);
        for t in known {
            if path.first() == Some(&t) {
                continue;
            }
            let other: HashSet<u32> = self.path(t).into_iter().collect();
            // Trim the path to the deepest node shared with `other`.
            match path.iter().position(|n| other.contains(n)) {
                Some(i) => {
                    path.drain(..i);
                }
                None => return Some(1),
            }
        }
        path.first().copied()
    }
}

fn split_dmp(line: &str) -> impl Iterator<Item = &str> {
    line.trim_end_matches(['\n', '\r'])
        .trim_end_matches("\t|")
        .split("\t|\t")
}

/// Loads the lineage for `wanted` taxa (and all their ancestors) from a taxdump folder.
/// Returns the nodes plus a map from obsolete (merged) taxids to their replacements.
pub fn load_subset(dir: &Path, wanted: &HashSet<u32>) -> Result<(Vec<TaxNode>, HashMap<u32, u32>)> {
    let nodes_path = dir.join("nodes.dmp");
    let names_path = dir.join("names.dmp");
    if !nodes_path.is_file() || !names_path.is_file() {
        bail!(
            "taxonomy folder {} must contain nodes.dmp and names.dmp (NCBI taxdump)",
            dir.display()
        );
    }

    let mut merged = HashMap::new();
    let merged_path = dir.join("merged.dmp");
    if merged_path.is_file() {
        for line in BufReader::new(File::open(&merged_path)?).lines() {
            let line = line?;
            let mut f = split_dmp(&line);
            if let (Some(old), Some(new)) = (f.next(), f.next())
                && let (Ok(old), Ok(new)) = (old.trim().parse::<u32>(), new.trim().parse::<u32>())
                && wanted.contains(&old)
            {
                merged.insert(old, new);
            }
        }
    }

    let mut parent: HashMap<u32, (u32, String)> = HashMap::with_capacity(3_000_000);
    let reader = BufReader::with_capacity(
        1 << 20,
        File::open(&nodes_path).with_context(|| format!("opening {}", nodes_path.display()))?,
    );
    for line in reader.lines() {
        let line = line?;
        let mut f = split_dmp(&line);
        let (Some(id), Some(p), Some(rank)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        let (Ok(id), Ok(p)) = (id.trim().parse::<u32>(), p.trim().parse::<u32>()) else {
            continue;
        };
        parent.insert(id, (p, rank.trim().to_string()));
    }
    if parent.is_empty() {
        bail!("{} is empty or unreadable", nodes_path.display());
    }

    // Wanted taxa plus all ancestors.
    let mut needed: HashSet<u32> = HashSet::new();
    let starts = wanted.iter().map(|t| merged.get(t).copied().unwrap_or(*t));
    for t in starts {
        let mut cur = t;
        while needed.insert(cur) {
            match parent.get(&cur) {
                Some(&(p, _)) if p != cur => cur = p,
                _ => break,
            }
        }
    }

    let mut names: HashMap<u32, String> = HashMap::with_capacity(needed.len());
    let reader = BufReader::with_capacity(
        1 << 20,
        File::open(&names_path).with_context(|| format!("opening {}", names_path.display()))?,
    );
    for line in reader.lines() {
        let line = line?;
        let mut f = split_dmp(&line);
        let (Some(id), Some(name), _, Some(class)) = (f.next(), f.next(), f.next(), f.next())
        else {
            continue;
        };
        if class.trim() != "scientific name" {
            continue;
        }
        if let Ok(id) = id.trim().parse::<u32>()
            && needed.contains(&id)
        {
            names.insert(id, name.to_string());
        }
    }

    let mut out = Vec::with_capacity(needed.len());
    for &id in &needed {
        let Some((p, rank)) = parent.get(&id) else {
            continue;
        };
        let mut lineage: [Option<String>; 8] = Default::default();
        let mut cur = id;
        for _ in 0..200 {
            let Some((cp, crank)) = parent.get(&cur) else {
                break;
            };
            if let Some(r) = Rank::from_ncbi(crank) {
                let slot = &mut lineage[r as usize];
                if slot.is_none() {
                    *slot = names.get(&cur).cloned();
                }
            }
            if *cp == cur {
                break;
            }
            cur = *cp;
        }
        out.push(TaxNode {
            taxid: id,
            parent: *p,
            rank: rank.clone(),
            name: names
                .get(&id)
                .cloned()
                .unwrap_or_else(|| format!("taxid {id}")),
            lineage,
        });
    }
    out.sort_by_key(|n| n.taxid);
    Ok((out, merged))
}

/// Quick check used by the database manager.
pub fn is_taxdump_dir(dir: &Path) -> bool {
    dir.join("nodes.dmp").is_file() && dir.join("names.dmp").is_file()
}

pub fn taxdump_dir_error(dir: &Path) -> anyhow::Error {
    anyhow::anyhow!(
        "no NCBI taxdump in {} (need nodes.dmp and names.dmp)",
        dir.display()
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;

    /// Tiny taxonomy:
    /// 1 root ─ 2 Bacteria(domain) ─ 10 Pseudomonadota(phylum) ─ 100 Escherichia(genus) ─ 1000 E. coli(species)
    ///                                                                                   └ 1001 E. albertii(species)
    ///        └ 3 Eukaryota(superkingdom) ─ 9606 Homo sapiens(species)
    pub fn write_taxdump(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        let nodes = [
            (1, 1, "no rank"),
            (2, 1, "domain"),
            (3, 1, "superkingdom"),
            (10, 2, "phylum"),
            (100, 10, "genus"),
            (1000, 100, "species"),
            (1001, 100, "species"),
            (9606, 3, "species"),
        ];
        let mut s = String::new();
        for (id, p, r) in nodes {
            s.push_str(&format!("{id}\t|\t{p}\t|\t{r}\t|\t\t|\t0\t|\n"));
        }
        fs::write(dir.join("nodes.dmp"), s).unwrap();
        let names = [
            (1, "root"),
            (2, "Bacteria"),
            (3, "Eukaryota"),
            (10, "Pseudomonadota"),
            (100, "Escherichia"),
            (1000, "Escherichia coli"),
            (1001, "Escherichia albertii"),
            (9606, "Homo sapiens"),
        ];
        let mut s = String::new();
        for (id, n) in names {
            s.push_str(&format!("{id}\t|\t{n}\t|\t\t|\tscientific name\t|\n"));
            s.push_str(&format!("{id}\t|\t{n} syn\t|\t\t|\tsynonym\t|\n"));
        }
        fs::write(dir.join("names.dmp"), s).unwrap();
        fs::write(dir.join("merged.dmp"), "999\t|\t1000\t|\n").unwrap();
    }

    #[test]
    fn subset_lineage_and_merged() {
        let t = tempfile::tempdir().unwrap();
        write_taxdump(t.path());
        let wanted: HashSet<u32> = [999, 9606].into_iter().collect();
        let (nodes, merged) = load_subset(t.path(), &wanted).unwrap();
        assert_eq!(merged.get(&999), Some(&1000));
        let ecoli = nodes.iter().find(|n| n.taxid == 1000).unwrap();
        assert_eq!(ecoli.name, "Escherichia coli");
        assert_eq!(
            ecoli.lineage[Rank::Domain as usize].as_deref(),
            Some("Bacteria")
        );
        assert_eq!(
            ecoli.lineage[Rank::Genus as usize].as_deref(),
            Some("Escherichia")
        );
        assert_eq!(ecoli.lineage[Rank::Class as usize], None);
        let human = nodes.iter().find(|n| n.taxid == 9606).unwrap();
        assert_eq!(
            human.lineage[Rank::Domain as usize].as_deref(),
            Some("Eukaryota")
        );
        assert!(nodes.iter().any(|n| n.taxid == 1));
    }

    #[test]
    fn lca() {
        let mut tree = Tree::default();
        for (id, p) in [
            (1, 1),
            (2, 1),
            (3, 1),
            (10, 2),
            (100, 10),
            (1000, 100),
            (1001, 100),
            (9606, 3),
        ] {
            tree.insert(id, p);
        }
        assert_eq!(tree.lca(&[1000]), Some(1000));
        assert_eq!(tree.lca(&[1000, 1000]), Some(1000));
        assert_eq!(tree.lca(&[1000, 1001]), Some(100));
        assert_eq!(tree.lca(&[1000, 10]), Some(10));
        assert_eq!(tree.lca(&[1000, 9606]), Some(1));
        assert_eq!(tree.lca(&[0, 1001]), Some(1001));
        assert_eq!(tree.lca(&[0]), None);
    }

    #[test]
    fn missing_dir_errors() {
        let t = tempfile::tempdir().unwrap();
        assert!(load_subset(t.path(), &HashSet::new()).is_err());
    }
}
