use anyhow::Result;
use rusqlite::{params, Connection};
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Chat { pub id: String, pub title: String, pub model_id: String }

#[derive(Clone, Debug)]
pub struct Attachment {
    pub file_name: String,
    pub path: String,
    pub mime_type: String,
    pub kind: String,
}

#[derive(Clone, Debug)]
pub struct Message {
    pub role: String,
    pub content: String,
    pub attachments: Vec<Attachment>,
}

pub struct Database { conn: Connection }

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE IF NOT EXISTS chats(
               id TEXT PRIMARY KEY, title TEXT NOT NULL, model_id TEXT NOT NULL,
               created_at TEXT DEFAULT CURRENT_TIMESTAMP
             );
             CREATE TABLE IF NOT EXISTS messages(
               id INTEGER PRIMARY KEY AUTOINCREMENT, chat_id TEXT NOT NULL,
               role TEXT NOT NULL, content TEXT NOT NULL,
               created_at TEXT DEFAULT CURRENT_TIMESTAMP
             );
             CREATE TABLE IF NOT EXISTS attachments(
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               message_id INTEGER NOT NULL,
               file_name TEXT NOT NULL,
               path TEXT NOT NULL,
               mime_type TEXT NOT NULL,
               kind TEXT NOT NULL,
               created_at TEXT DEFAULT CURRENT_TIMESTAMP
             );
             CREATE INDEX IF NOT EXISTS idx_attachments_message_id ON attachments(message_id);"
        )?;
        Ok(Self { conn })
    }

    pub fn chats(&self) -> Result<Vec<Chat>> {
        let mut statement = self.conn.prepare(
            "SELECT id,title,model_id FROM chats ORDER BY created_at DESC"
        )?;
        let rows = statement.query_map([], |row| Ok(Chat {
            id: row.get(0)?,
            title: row.get(1)?,
            model_id: row.get(2)?,
        }))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn create_chat(&self, id: &str, title: &str, model: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO chats(id,title,model_id) VALUES(?1,?2,?3)",
            params![id,title,model],
        )?;
        Ok(())
    }

    pub fn rename_chat(&self, id: &str, title: &str) -> Result<()> {
        self.conn.execute("UPDATE chats SET title=?1 WHERE id=?2", params![title,id])?;
        Ok(())
    }

    pub fn delete_chat(&self, id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM attachments WHERE message_id IN (SELECT id FROM messages WHERE chat_id=?1)",
            [id],
        )?;
        self.conn.execute("DELETE FROM messages WHERE chat_id=?1", [id])?;
        self.conn.execute("DELETE FROM chats WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn clear_memory(&self) -> Result<()> {
        self.conn.execute_batch("DELETE FROM attachments; DELETE FROM messages; DELETE FROM chats;")?;
        Ok(())
    }

    pub fn messages(&self, chat_id: &str) -> Result<Vec<Message>> {
        let message_rows: Vec<(i64, String, String)> = {
            let mut statement = self.conn.prepare(
                "SELECT id,role,content FROM messages WHERE chat_id=?1 ORDER BY id"
            )?;
            let rows = statement.query_map([chat_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };

        let mut messages = Vec::with_capacity(message_rows.len());
        for (message_id, role, content) in message_rows {
            let mut statement = self.conn.prepare(
                "SELECT file_name,path,mime_type,kind FROM attachments WHERE message_id=?1 ORDER BY id"
            )?;
            let rows = statement.query_map([message_id], |row| Ok(Attachment {
                file_name: row.get(0)?,
                path: row.get(1)?,
                mime_type: row.get(2)?,
                kind: row.get(3)?,
            }))?;
            messages.push(Message {
                role,
                content,
                attachments: rows.collect::<rusqlite::Result<Vec<_>>>()?,
            });
        }
        Ok(messages)
    }

    pub fn add_message(&self, chat_id: &str, role: &str, content: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO messages(chat_id,role,content) VALUES(?1,?2,?3)",
            params![chat_id,role,content],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn add_attachment(&self, message_id: i64, attachment: &Attachment) -> Result<()> {
        self.conn.execute(
            "INSERT INTO attachments(message_id,file_name,path,mime_type,kind) VALUES(?1,?2,?3,?4,?5)",
            params![message_id,attachment.file_name,attachment.path,attachment.mime_type,attachment.kind],
        )?;
        Ok(())
    }
}
