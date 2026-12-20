use crate::i18n::text;
use anyhow::{Result, ensure};
use rusqlite::Connection;

// Append-only. A database made by a newer build is never modified by an older one.
const MIGRATIONS: &[&str] = &[include_str!("../migrations/001_initial.sql")];

pub fn migrate(db: &mut Connection) -> Result<()> {
    let current: usize =
        db.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))? as usize;
    ensure!(current <= MIGRATIONS.len(), text::needs_update());
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let tx = db.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as u32)?;
        tx.commit()?;
    }
    Ok(())
}

#[test]
fn forward_only() -> Result<()> {
    let mut db = Connection::open_in_memory()?;
    migrate(&mut db)?;
    migrate(&mut db)?;
    db.pragma_update(None, "user_version", 9999)?;
    assert!(migrate(&mut db).is_err());
    Ok(())
}
