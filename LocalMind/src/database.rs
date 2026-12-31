use anyhow::Result;
use rusqlite::{params, Connection};
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Chat { pub id: String, pub title: String, pub model_id: String }
#[derive(Clone, Debug)]
pub struct Message { pub role: String, pub content: String }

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
             );"
        )?;
        Ok(Self { conn })
    }
    pub fn chats(&self) -> Result<Vec<Chat>> {
        let mut s=self.conn.prepare("SELECT id,title,model_id FROM chats ORDER BY created_at DESC")?;
        let rows=s.query_map([], |r| Ok(Chat{id:r.get(0)?,title:r.get(1)?,model_id:r.get(2)?}))?;
        Ok(rows.filter_map(Result::ok).collect())
    }
    pub fn create_chat(&self,id:&str,title:&str,model:&str)->Result<()> {
        self.conn.execute("INSERT INTO chats(id,title,model_id) VALUES(?1,?2,?3)",params![id,title,model])?; Ok(())
    }
    pub fn rename_chat(&self,id:&str,title:&str)->Result<()> {
        self.conn.execute("UPDATE chats SET title=?1 WHERE id=?2",params![title,id])?; Ok(())
    }
    pub fn delete_chat(&self,id:&str)->Result<()> {
        self.conn.execute("DELETE FROM messages WHERE chat_id=?1",[id])?;
        self.conn.execute("DELETE FROM chats WHERE id=?1",[id])?; Ok(())
    }
    pub fn clear_memory(&self) -> Result<()> {
        self.conn.execute_batch("DELETE FROM messages; DELETE FROM chats;")?;
        Ok(())
    }
    pub fn messages(&self,id:&str)->Result<Vec<Message>> {
        let mut s=self.conn.prepare("SELECT role,content FROM messages WHERE chat_id=?1 ORDER BY id")?;
        let rows=s.query_map([id],|r|Ok(Message{role:r.get(0)?,content:r.get(1)?}))?;
        Ok(rows.filter_map(Result::ok).collect())
    }
    pub fn add_message(&self,id:&str,role:&str,content:&str)->Result<()> {
        self.conn.execute("INSERT INTO messages(chat_id,role,content) VALUES(?1,?2,?3)",params![id,role,content])?; Ok(())
    }
}
