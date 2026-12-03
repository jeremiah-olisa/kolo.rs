use std::collections::BTreeSet;
use std::path::PathBuf;

pub struct Manifest {
    pub path: PathBuf,
    pub name: String,
    pub dependencies: BTreeSet<String>,
}
