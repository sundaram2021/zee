use super::{Chat, Provider, Repo};
use anyhow::Result;
use std::path::PathBuf;

// Never expose a compact archive as a writable Chat.
#[derive(Clone)]
pub struct ChatRow {
    chat: Chat,
    archived_pin: bool,
}

impl From<Chat> for ChatRow {
    fn from(chat: Chat) -> Self {
        let mut row = Self {
            chat,
            archived_pin: false,
        };
        row.compact();
        row
    }
}

impl ChatRow {
    pub fn compact(&mut self) {
        if self.chat.done {
            self.archived_pin |= !self.chat.notes.is_empty();
            self.chat.notes = String::new();
        }
    }
    pub fn id(&self) -> &str {
        &self.chat.id
    }
    pub fn title(&self) -> &str {
        &self.chat.title
    }
    pub fn provider(&self) -> Provider {
        self.chat.provider
    }
    pub fn has_notes(&self) -> bool {
        self.archived_pin || !self.chat.notes.is_empty()
    }
    pub fn done(&self) -> bool {
        self.chat.done
    }
    pub fn branch(&self) -> String {
        self.chat.branch()
    }
    pub fn log(&self, repo: &Repo) -> PathBuf {
        repo.log(&self.chat)
    }
    pub fn active(&self) -> Option<&Chat> {
        (!self.chat.done).then_some(&self.chat)
    }
    pub fn active_mut(&mut self) -> Option<&mut Chat> {
        (!self.chat.done).then_some(&mut self.chat)
    }
}

impl Repo {
    pub fn chat_list(&self) -> Result<Vec<ChatRow>> {
        Ok(self.chat_list_with_warning()?.0)
    }

    pub fn chat_list_with_warning(&self) -> Result<(Vec<ChatRow>, String)> {
        self.load_chats(ChatRow::from, ChatRow::id)
    }
}

#[test]
fn pin_storage_is_released_only_after_archiving() {
    let mut row = ChatRow::from(Chat {
        id: "a".repeat(32),
        title: "test".into(),
        provider: Provider::Codex,
        base: "main".into(),
        start: String::new(),
        notes: "n".repeat(8192),
        pr: None,
        done: false,
        missing_record: false,
    });
    assert_eq!(row.active().unwrap().notes.len(), 8192);
    row.active_mut().unwrap().done = true;
    row.compact();
    assert_eq!(row.chat.notes.capacity(), 0);
    assert!(row.has_notes() && row.active().is_none());
}
