//! What Tailwind makes of its own classes, as tools/tailwind-data.mjs asked it.

use std::sync::OnceLock;

use rustc_hash::FxHashMap;

pub struct Class {
    pub declarations: &'static str,
    /// The rules, each as its context and the properties it sets.
    pub sets: &'static str,
    /// An old name, which is not offered.
    pub is_hidden: bool,
}

/// One of the things a class with a value can mean.
pub struct Utility {
    /// The namespaces of the theme that have its values, numbers it takes, and letters of the shapes and hints.
    pub kinds: &'static str,
    pub declarations: &'static str,
    pub sets: &'static str,
    pub flags: &'static str,
    /// The numbers that completion offers.
    pub values: &'static str,
}

impl Utility {
    pub fn has_flag(&self, flag: char) -> bool {
        self.flags.contains(flag)
    }

    /// The letters after `[` or `(`.
    pub fn letters(&self, open: char) -> &'static str {
        self.kinds.split(' ').find_map(|kind| kind.strip_prefix(open)).unwrap_or_default()
    }

    pub fn namespaces(&self) -> impl Iterator<Item = &'static str> {
        self.kinds.split(' ').filter(|kind| kind.starts_with("--"))
    }

    pub fn takes(&self, kind: &str) -> bool {
        self.kinds.split(' ').any(|known| known == kind)
    }
}

pub struct Variant {
    /// What can follow it: `s` nothing, `i` a number, `w` a word, `a` brackets, `b` a breakpoint, `c` a container.
    pub kinds: &'static str,
    /// The first letters of the ones that can be before it.
    pub compounds: &'static str,
    pub values: &'static str,
    pub dash: &'static str,
    /// The selector or query, if it is only one.
    pub rule: &'static str,
}

pub struct Table {
    pub version: &'static str,
    pub theme: Vec<(&'static str, &'static str)>,
    /// In the order of the file, for completion.
    pub names: Vec<&'static str>,
    pub classes: FxHashMap<&'static str, Class>,
    /// Paths of the theme that version 3 had: `colors` with the paths in it.
    pub old_paths: Vec<(&'static str, &'static str)>,
    pub roots: Vec<&'static str>,
    pub utilities: FxHashMap<&'static str, Vec<Utility>>,
    pub variant_names: Vec<&'static str>,
    pub variants: FxHashMap<&'static str, Variant>,
}

pub fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| read(include_str!("../../data/tailwind.tsv")))
}

fn read(data: &'static str) -> Table {
    let mut table = Table {
        version: "",
        theme: Vec::new(),
        names: Vec::new(),
        classes: FxHashMap::default(),
        old_paths: Vec::new(),
        roots: Vec::new(),
        utilities: FxHashMap::default(),
        variant_names: Vec::new(),
        variants: FxHashMap::default(),
    };
    let (mut sets, mut values) = (Vec::new(), Vec::new());
    for line in data.split_terminator('\n') {
        let mut fields = line.split('\t');
        let mut next = || fields.next().unwrap_or_default();
        let find = |list: &[&'static str], index: &str| -> &'static str {
            index.parse().ok().and_then(|index: usize| list.get(index).copied()).unwrap_or_default()
        };
        match next() {
            "V" => table.version = next(),
            "t" => table.theme.push((next(), next())),
            "s" => sets.push(next()),
            "l" => values.push(next()),
            "o" => table.old_paths.push((next(), next())),
            "c" => {
                let name = next();
                table.names.push(name);
                let class = Class {
                    declarations: next(),
                    sets: find(&sets, next()),
                    is_hidden: !next().is_empty(),
                };
                table.classes.insert(name, class);
            }
            "f" => {
                let root = next();
                if table.roots.last() != Some(&root) {
                    table.roots.push(root);
                }
                table.utilities.entry(root).or_default().push(Utility {
                    kinds: next(),
                    declarations: next(),
                    sets: find(&sets, next()),
                    flags: next(),
                    values: find(&values, next()),
                });
            }
            "v" => {
                let name = next();
                table.variant_names.push(name);
                let variant = Variant {
                    kinds: next(),
                    compounds: next(),
                    values: next(),
                    dash: next(),
                    rule: next(),
                };
                table.variants.insert(name, variant);
            }
            _ => {}
        }
    }
    table
}
