use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitHeadKind {
    Branch(String),
    Detached(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHead {
    pub repo_root: PathBuf,
    pub head: GitHeadKind,
}

impl GitHead {
    pub fn label(&self) -> String {
        match &self.head {
            GitHeadKind::Branch(name) => name.clone(),
            GitHeadKind::Detached(sha) => format!("{sha} (detached)"),
        }
    }
}
