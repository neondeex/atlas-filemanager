use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;

pub enum UndoEntry {
    /// Exact (source, destination) pairs as executed — survives conflict
    /// renames, where the destination name differs from the source name.
    Move { pairs: Vec<(PathBuf, PathBuf)> },
    /// Exact (source, destination) pairs of a copy; undo trashes the
    /// destinations, redo copies again.
    Copy { pairs: Vec<(PathBuf, PathBuf)> },
    /// Every (old, new) pair of one rename action, so a batch is one undo step.
    Rename { pairs: Vec<(PathBuf, PathBuf)> },
    /// Trashed paths sent to recycle bin; undo restores them back to original location.
    Trash { paths: Vec<PathBuf> },
}

/// What started a run of renames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameRun {
    New,
    Undo,
    Redo,
}

#[derive(Default)]
pub struct UndoStack {
    /// Renames that are not finished yet, by operation. They enter the history
    /// when it is known which files were renamed.
    pub running: HashMap<u64, (RenameRun, UndoEntry)>,
    pub undo: VecDeque<UndoEntry>,
    pub redo: VecDeque<UndoEntry>,
}

impl UndoStack {
    pub fn push(&mut self, entry: UndoEntry) {
        self.redo.clear();
        self.undo.push_back(entry);
        if self.undo.len() > 50 {
            self.undo.pop_front();
        }
    }

    pub fn start_renames(&mut self, id: u64, run: RenameRun, pairs: Vec<(PathBuf, PathBuf)>) {
        self.running.insert(id, (run, UndoEntry::Rename { pairs }));
    }

    /// Record a finished run of renames. `done` are the (old, new) pairs of the
    /// run that were renamed; `failed` can be tried again, so they stay where the
    /// run came from. A run removed from `running` meanwhile leaves no trace.
    pub fn finish_renames(
        &mut self,
        id: u64,
        done: Vec<(PathBuf, PathBuf)>,
        failed: Vec<(PathBuf, PathBuf)>,
    ) {
        let Some((run, _)) = self.running.remove(&id) else {
            return;
        };
        let entry = |pairs: Vec<_>| (!pairs.is_empty()).then_some(UndoEntry::Rename { pairs });
        // An undo runs the pairs backwards; the history keeps them forwards.
        let forwards = |pairs: Vec<(PathBuf, PathBuf)>| {
            entry(pairs.into_iter().map(|(from, to)| (to, from)).collect())
        };
        match run {
            RenameRun::New => {
                if let Some(entry) = entry(done) {
                    self.push(entry);
                }
            }
            RenameRun::Undo => {
                self.undo.extend(forwards(failed));
                self.redo.extend(forwards(done));
            }
            RenameRun::Redo => {
                self.redo.extend(entry(failed));
                self.undo.extend(entry(done));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(from: &str, to: &str) -> (PathBuf, PathBuf) {
        (from.into(), to.into())
    }

    fn renames(stack: &VecDeque<UndoEntry>) -> Vec<Vec<(PathBuf, PathBuf)>> {
        stack
            .iter()
            .map(|entry| match entry {
                UndoEntry::Rename { pairs } => pairs.clone(),
                _ => Vec::new(),
            })
            .collect()
    }

    /// A stack after one run of renames.
    fn finished(
        run: RenameRun,
        done: Vec<(PathBuf, PathBuf)>,
        failed: Vec<(PathBuf, PathBuf)>,
    ) -> UndoStack {
        let mut stack = UndoStack::default();
        stack.start_renames(1, run, [done.clone(), failed.clone()].concat());
        assert!(stack.undo.is_empty() && stack.redo.is_empty());
        stack.finish_renames(1, done, failed);
        assert!(stack.running.is_empty());
        stack
    }

    #[test]
    fn only_finished_renames_enter_the_history() {
        let stack = finished(RenameRun::New, vec![], vec![pair("a", "b")]);
        assert!(stack.undo.is_empty());
        let stack = finished(
            RenameRun::New,
            vec![pair("a", "b")],
            vec![pair("locked", "c")],
        );
        assert_eq!(renames(&stack.undo), [[pair("a", "b")]]);
    }

    #[test]
    fn renames_forgotten_while_running_stay_out_of_the_history() {
        let mut stack = UndoStack::default();
        stack.start_renames(1, RenameRun::New, vec![pair("private", "b")]);
        stack.running.clear();
        stack.finish_renames(1, vec![pair("private", "b")], vec![]);
        assert!(stack.undo.is_empty());
    }

    #[test]
    fn a_partly_undone_batch_can_be_redone_and_undone_further() {
        let stack = finished(RenameRun::Undo, vec![pair("b", "a")], vec![pair("d", "c")]);
        assert_eq!(renames(&stack.redo), [[pair("a", "b")]]);
        assert_eq!(renames(&stack.undo), [[pair("c", "d")]]);

        let stack = finished(RenameRun::Redo, vec![pair("a", "b")], vec![pair("c", "d")]);
        assert_eq!(renames(&stack.undo), [[pair("a", "b")]]);
        assert_eq!(renames(&stack.redo), [[pair("c", "d")]]);
    }
}
