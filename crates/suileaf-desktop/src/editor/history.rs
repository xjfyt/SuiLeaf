//! 内存历史按字节差异存储。每次变更只保存被替换的片段及前后选区。

use std::collections::VecDeque;
use std::ops::Range;

use zeroize::Zeroizing;

use super::{Cursor, Editor};

const MAX_CHANGES: usize = 512;
const MAX_BYTES: usize = 8 * 1024 * 1024;

struct Change {
    at: usize,
    old: Zeroizing<String>,
    new: Zeroizing<String>,
    before: Cursor,
    after: Cursor,
}

impl Change {
    fn bytes(&self) -> usize {
        self.old.len() + self.new.len()
    }
}

#[derive(Default)]
pub(super) struct History {
    undo: VecDeque<Change>,
    redo: Vec<Change>,
    undo_bytes: usize,
}

impl History {
    fn push(&mut self, change: Change) {
        self.undo_bytes += change.bytes();
        self.undo.push_back(change);
        while self.undo.len() > MAX_CHANGES || (self.undo.len() > 1 && self.undo_bytes > MAX_BYTES)
        {
            if let Some(old) = self.undo.pop_front() {
                self.undo_bytes -= old.bytes();
            }
        }
    }
}

impl Editor {
    pub fn can_undo(&self) -> bool {
        !self.history.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.history.redo.is_empty()
    }

    fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.layout_valid = false;
        self.rich.invalidate();
    }

    pub(super) fn replace(&mut self, range: Range<usize>, text: &str, after: Cursor) {
        let Some(old) = self.body.get(range.clone()) else {
            return;
        };
        if old == text {
            self.select(after);
            return;
        }
        let before = self.cursor;
        let old = Zeroizing::new(old.to_owned());
        let at = range.start;
        self.body.replace_range(range, text);
        self.select(after);
        self.history.redo.clear();
        self.history.push(Change {
            at,
            old,
            new: Zeroizing::new(text.to_owned()),
            before,
            after: self.cursor,
        });
        self.changed();
    }

    pub(super) fn undo(&mut self, redo: bool) -> bool {
        if redo {
            let Some(change) = self.history.redo.pop() else {
                return false;
            };
            self.body
                .replace_range(change.at..change.at + change.old.len(), &change.new);
            self.select(change.after);
            self.history.push(change);
        } else {
            let Some(change) = self.history.undo.pop_back() else {
                return false;
            };
            self.history.undo_bytes -= change.bytes();
            self.body
                .replace_range(change.at..change.at + change.new.len(), &change.old);
            self.select(change.before);
            self.history.redo.push(change);
        }
        self.changed();
        true
    }
}
