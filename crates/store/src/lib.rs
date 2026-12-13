//! Almacén local del aprendizaje (S11): SQLite con **solo palabras sueltas**, nunca frases.
//!
//! Privacidad: el propio almacén filtra todo lo que recibe (`normalize`), venga de quien venga;
//! las fechas se guardan en días (no en segundos) para no dejar rastro de la hora a la que se
//! escribe. No depende del motor: define sus propios tipos.

mod learned;
mod writer;

pub use learned::{
    BigramRow, CorrRow, Learned, Thresholds, UnkRow, UserWordRow, derive, derive_with_words,
};
pub use writer::{Writer, WriterHandle, delete_files};

use rusqlite::{Connection, params};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const SCHEMA_VERSION: i32 = 3;
/// Tope de filas por tabla; al pasarlo se borran las más antiguas hasta el 90 %.
const MAX_ROWS: i64 = 20_000;
/// Las palabras desconocidas vistas una sola vez y más viejas que esto se borran.
const UNKNOWN_TTL_DAYS: i64 = 180;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Auto,
    Context,
    Cycle,
    Typo,
}

impl Kind {
    fn code(self) -> i64 {
        match self {
            Kind::Auto => 1,
            Kind::Context => 2,
            Kind::Cycle => 3,
            Kind::Typo => 4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Accepted,
    Undone,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record {
    Correction {
        typed: String,
        fixed: String,
        kind: Kind,
        outcome: Outcome,
    },
    Unknown {
        word: String,
    },
    /// Con la palabra anterior `prev`, `typed` se cambió a `form` (S13).
    Context {
        prev: String,
        typed: String,
        form: String,
        outcome: Outcome,
    },
    /// Respuesta a una pregunta de la píldora (S21i): `accepted` = «sí, aprende esta palabra»;
    /// si no, «no preguntes más por ella».
    UserWord {
        word: String,
        accepted: bool,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    pub corrections: u64,
    pub accepted: u64,
    pub undone: u64,
    pub unknown: u64,
    /// (escrita, corregida, veces deshecha), de más a menos.
    pub top_undone: Vec<(String, String, u64)>,
    /// (palabra, veces vista), de más a menos.
    pub top_unknown: Vec<(String, u64)>,
}

#[derive(Debug)]
pub enum StoreError {
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
    /// La base la creó una versión más nueva de ESGRAM.
    TooNew(i32),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Sqlite(e) => write!(f, "base de datos: {e}"),
            StoreError::Io(e) => write!(f, "archivo: {e}"),
            StoreError::TooNew(v) => write!(f, "la base es de una versión más nueva ({v})"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> Self {
        StoreError::Sqlite(e)
    }
}

impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> Self {
        StoreError::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// `%APPDATA%\esgram\learn.db`.
pub fn default_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("esgram").join("learn.db"))
}

fn today() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| (d.as_secs() / 86_400) as i64)
}

/// Filtro de privacidad: devuelve la palabra en minúsculas si es algo que se puede guardar.
/// `min`: longitud mínima en caracteres.
pub fn normalize(word: &str, min: usize) -> Option<String> {
    let word = word.trim();
    let n = word.chars().count();
    if !(min..=30).contains(&n) || !word.chars().all(char::is_alphabetic) {
        return None;
    }
    // Solo minúsculas, Capitalizada o MAYÚSCULAS: las mezclas (`aBcD`) suelen ser contraseñas.
    let first_upper = word.chars().next().is_some_and(char::is_uppercase);
    let upper = word.chars().filter(|c| c.is_uppercase()).count();
    if !(upper == 0 || (upper == 1 && first_upper) || upper == n) {
        return None;
    }
    let lower = word.to_lowercase();
    if !lower.chars().any(is_vowel) {
        return None;
    }
    let cs: Vec<char> = lower.chars().collect();
    if cs.windows(3).any(|w| w[0] == w[1] && w[1] == w[2]) {
        return None;
    }
    Some(lower)
}

fn is_vowel(c: char) -> bool {
    matches!(
        c,
        'a' | 'e' | 'i' | 'o' | 'u' | 'y' | 'á' | 'é' | 'í' | 'ó' | 'ú' | 'ü'
    )
}

pub struct Store {
    conn: Connection,
}

impl Store {
    /// Abre (o crea) la base. Si está corrupta la aparta como `.corrupt` y crea una nueva.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        match Self::try_open(path) {
            Ok(store) => Ok(store),
            Err(StoreError::TooNew(v)) => Err(StoreError::TooNew(v)),
            Err(_) => {
                let mut bad = path.as_os_str().to_owned();
                bad.push(".corrupt");
                let _ = std::fs::rename(path, PathBuf::from(bad));
                for ext in ["-wal", "-shm"] {
                    let mut side = path.as_os_str().to_owned();
                    side.push(ext);
                    let _ = std::fs::remove_file(PathBuf::from(side));
                }
                Self::try_open(path)
            }
        }
    }

    fn try_open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        let check: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        if check != "ok" {
            return Err(StoreError::Sqlite(rusqlite::Error::ExecuteReturnedResults));
        }
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "secure_delete", "ON")?;
        conn.busy_timeout(std::time::Duration::from_millis(2000))?;
        let mut store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    pub fn user_version(&self) -> Result<i32> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }

    fn migrate(&mut self) -> Result<()> {
        let v = self.user_version()?;
        if v > SCHEMA_VERSION {
            return Err(StoreError::TooNew(v));
        }
        if v < 1 {
            let tx = self.conn.transaction()?;
            tx.execute_batch(
                "CREATE TABLE corrections(
                    typed TEXT NOT NULL, fixed TEXT NOT NULL, kind INTEGER NOT NULL,
                    accepted INTEGER NOT NULL DEFAULT 0, undone INTEGER NOT NULL DEFAULT 0,
                    last_ts INTEGER NOT NULL, PRIMARY KEY(typed, fixed, kind)) WITHOUT ROWID;
                 CREATE TABLE unknown_words(
                    word TEXT PRIMARY KEY, count INTEGER NOT NULL,
                    first_ts INTEGER NOT NULL, last_ts INTEGER NOT NULL) WITHOUT ROWID;
                 CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
                 CREATE INDEX corrections_ts ON corrections(last_ts);
                 CREATE INDEX unknown_ts ON unknown_words(last_ts);",
            )?;
            tx.execute(
                "INSERT INTO meta(key, value) VALUES('created_day', ?1)",
                params![today().to_string()],
            )?;
            tx.pragma_update(None, "user_version", 1)?;
            tx.commit()?;
        }
        if self.user_version()? < 2 {
            let tx = self.conn.transaction()?;
            tx.execute_batch(
                "CREATE TABLE bigrams(
                    prev TEXT NOT NULL, typed TEXT NOT NULL, form TEXT NOT NULL,
                    chosen INTEGER NOT NULL DEFAULT 0, rejected INTEGER NOT NULL DEFAULT 0,
                    days INTEGER NOT NULL DEFAULT 1, last_ts INTEGER NOT NULL,
                    PRIMARY KEY(prev, typed, form)) WITHOUT ROWID;
                 CREATE INDEX bigrams_ts ON bigrams(last_ts);",
            )?;
            tx.pragma_update(None, "user_version", 2)?;
            tx.commit()?;
        }
        if self.user_version()? < 3 {
            let tx = self.conn.transaction()?;
            tx.execute_batch(
                "CREATE TABLE user_words(
                    word TEXT PRIMARY KEY, state INTEGER NOT NULL, last_ts INTEGER NOT NULL
                 ) WITHOUT ROWID;",
            )?;
            tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            tx.commit()?;
        }
        Ok(())
    }

    /// Guarda un registro (filtrado). Devuelve cuántos se guardaron (0 o 1).
    pub fn record(&mut self, record: &Record) -> Result<usize> {
        self.record_batch(std::slice::from_ref(record))
    }

    /// Guarda un lote en una sola transacción y purga. Devuelve cuántos pasaron el filtro.
    pub fn record_batch(&mut self, records: &[Record]) -> Result<usize> {
        let day = today();
        let mut stored = 0;
        let tx = self.conn.transaction()?;
        for record in records {
            match record {
                Record::Correction {
                    typed,
                    fixed,
                    kind,
                    outcome,
                } => {
                    let (Some(typed), Some(fixed)) = (normalize(typed, 2), normalize(fixed, 2))
                    else {
                        continue;
                    };
                    if typed == fixed {
                        continue;
                    }
                    let (acc, und) = match outcome {
                        Outcome::Accepted => (1, 0),
                        Outcome::Undone => (0, 1),
                    };
                    tx.execute(
                        "INSERT INTO corrections(typed, fixed, kind, accepted, undone, last_ts)
                         VALUES(?1, ?2, ?3, ?4, ?5, ?6)
                         ON CONFLICT(typed, fixed, kind) DO UPDATE SET
                           accepted = accepted + excluded.accepted,
                           undone = undone + excluded.undone,
                           last_ts = excluded.last_ts",
                        params![typed, fixed, kind.code(), acc, und, day],
                    )?;
                    stored += 1;
                }
                Record::Context {
                    prev,
                    typed,
                    form,
                    outcome,
                } => {
                    let (Some(prev), Some(typed), Some(form)) =
                        (normalize(prev, 1), normalize(typed, 2), normalize(form, 2))
                    else {
                        continue;
                    };
                    if typed == form {
                        continue;
                    }
                    let (c, r) = match outcome {
                        Outcome::Accepted => (1, 0),
                        Outcome::Undone => (0, 1),
                    };
                    tx.execute(
                        "INSERT INTO bigrams(prev, typed, form, chosen, rejected, days, last_ts)
                         VALUES(?1, ?2, ?3, ?4, ?5, 1, ?6)
                         ON CONFLICT(prev, typed, form) DO UPDATE SET
                           chosen = chosen + excluded.chosen,
                           rejected = rejected + excluded.rejected,
                           days = days + CASE WHEN last_ts != excluded.last_ts THEN 1 ELSE 0 END,
                           last_ts = excluded.last_ts",
                        params![prev, typed, form, c, r, day],
                    )?;
                    stored += 1;
                }
                Record::UserWord { word, accepted } => {
                    let Some(word) = normalize(word, 3) else {
                        continue;
                    };
                    tx.execute(
                        "INSERT INTO user_words(word, state, last_ts) VALUES(?1, ?2, ?3)
                         ON CONFLICT(word) DO UPDATE SET
                           state = excluded.state, last_ts = excluded.last_ts",
                        params![word, i64::from(*accepted), day],
                    )?;
                    stored += 1;
                }
                Record::Unknown { word } => {
                    let Some(word) = normalize(word, 3) else {
                        continue;
                    };
                    tx.execute(
                        "INSERT INTO unknown_words(word, count, first_ts, last_ts)
                         VALUES(?1, 1, ?2, ?2)
                         ON CONFLICT(word) DO UPDATE SET
                           count = count + 1, last_ts = excluded.last_ts",
                        params![word, day],
                    )?;
                    stored += 1;
                }
            }
        }
        purge_tx(&tx, day)?;
        tx.commit()?;
        Ok(stored)
    }

    /// Purga por antigüedad y por tope de filas.
    pub fn purge(&mut self, now_day: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        purge_tx(&tx, now_day)?;
        tx.commit()?;
        Ok(())
    }

    pub fn stats(&self, top: usize) -> Result<Stats> {
        let top = top as i64;
        let (corrections, accepted, undone): (i64, i64, i64) = self.conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(accepted),0), COALESCE(SUM(undone),0) FROM corrections",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let unknown: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM unknown_words", [], |r| r.get(0))?;
        let mut stmt = self.conn.prepare(
            "SELECT typed, fixed, undone FROM corrections WHERE undone > 0
             ORDER BY undone DESC, typed LIMIT ?1",
        )?;
        let top_undone = stmt
            .query_map(params![top], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u64))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut stmt = self
            .conn
            .prepare("SELECT word, count FROM unknown_words ORDER BY count DESC, word LIMIT ?1")?;
        let top_unknown = stmt
            .query_map(params![top], |r| {
                Ok((r.get(0)?, r.get::<_, i64>(1)? as u64))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(Stats {
            corrections: corrections as u64,
            accepted: accepted as u64,
            undone: undone as u64,
            unknown: unknown as u64,
            top_undone,
            top_unknown,
        })
    }

    /// Calcula el perfil personal (excepciones, palabras conocidas, orden al ciclar).
    pub fn learned(&self, t: &Thresholds) -> Result<Learned> {
        let mut stmt = self
            .conn
            .prepare("SELECT typed, fixed, kind, accepted, undone FROM corrections")?;
        let corr = stmt
            .query_map([], |r| {
                Ok(CorrRow {
                    typed: r.get(0)?,
                    fixed: r.get(1)?,
                    kind: r.get(2)?,
                    accepted: r.get(3)?,
                    undone: r.get(4)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut stmt = self
            .conn
            .prepare("SELECT word, count, first_ts, last_ts FROM unknown_words")?;
        let unk = stmt
            .query_map([], |r| {
                Ok(UnkRow {
                    word: r.get(0)?,
                    count: r.get(1)?,
                    first_ts: r.get(2)?,
                    last_ts: r.get(3)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut stmt = self
            .conn
            .prepare("SELECT prev, typed, form, chosen, rejected, days FROM bigrams")?;
        let big = stmt
            .query_map([], |r| {
                Ok(BigramRow {
                    prev: r.get(0)?,
                    typed: r.get(1)?,
                    form: r.get(2)?,
                    chosen: r.get(3)?,
                    rejected: r.get(4)?,
                    days: r.get(5)?,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let mut stmt = self.conn.prepare("SELECT word, state FROM user_words")?;
        let words = stmt
            .query_map([], |r| {
                Ok(UserWordRow {
                    word: r.get(0)?,
                    accepted: r.get::<_, i64>(1)? != 0,
                })
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(derive_with_words(&corr, &unk, &big, &words, t))
    }

    /// Olvida todo lo aprendido de una palabra escrita. Devuelve cuántas filas se borraron.
    pub fn forget(&mut self, word: &str) -> Result<usize> {
        let w = word.to_lowercase();
        let a = self.conn.execute(
            "DELETE FROM corrections WHERE lower(typed) = ?1",
            params![w],
        )?;
        let b = self.conn.execute(
            "DELETE FROM unknown_words WHERE lower(word) = ?1",
            params![w],
        )?;
        let c = self.conn.execute(
            "DELETE FROM bigrams WHERE lower(typed) = ?1 OR lower(prev) = ?1 OR lower(form) = ?1",
            params![w],
        )?;
        let d = self
            .conn
            .execute("DELETE FROM user_words WHERE lower(word) = ?1", params![w])?;
        Ok(a + b + c + d)
    }

    /// Cambia si el archivo se modificó desde fuera (otro proceso): contador de `data_version`.
    pub fn data_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("PRAGMA data_version", [], |r| r.get(0))?)
    }

    /// Borra todo lo aprendido y compacta el archivo.
    pub fn clear(&mut self) -> Result<()> {
        self.conn.execute_batch(
            "DELETE FROM corrections; DELETE FROM unknown_words; DELETE FROM bigrams; DELETE FROM user_words;",
        )?;
        self.conn.execute_batch("VACUUM")?;
        let _ = self
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        Ok(())
    }
}

fn purge_tx(tx: &rusqlite::Transaction<'_>, now_day: i64) -> Result<()> {
    tx.execute(
        "DELETE FROM unknown_words WHERE count = 1 AND last_ts < ?1",
        params![now_day - UNKNOWN_TTL_DAYS],
    )?;
    // Un solo uso y más de 90 días: ruido, no costumbre.
    tx.execute(
        "DELETE FROM bigrams WHERE chosen + rejected <= 1 AND last_ts < ?1",
        params![now_day - 90],
    )?;
    for (table, key, order) in [
        (
            "bigrams",
            "prev, typed, form",
            "last_ts ASC, chosen + rejected ASC",
        ),
        (
            "corrections",
            "typed, fixed, kind",
            "(undone >= 2) ASC, last_ts ASC, accepted + undone ASC", // no se pierden las excepciones vivas
        ),
        ("unknown_words", "word", "last_ts ASC, count ASC"),
    ] {
        let rows: i64 = tx.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))?;
        if rows > MAX_ROWS {
            let drop = rows - MAX_ROWS * 9 / 10;
            tx.execute(
                &format!(
                    "DELETE FROM {table} WHERE ({key}) IN
                     (SELECT {key} FROM {table} ORDER BY {order} LIMIT ?1)"
                ),
                params![drop],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corr(t: &str, f: &str, outcome: Outcome) -> Record {
        Record::Correction {
            typed: t.into(),
            fixed: f.into(),
            kind: Kind::Auto,
            outcome,
        }
    }

    #[test]
    fn migracion_idempotente_y_version_nueva_rechazada() {
        let s = Store::open_in_memory().unwrap();
        assert_eq!(s.user_version().unwrap(), 3);
        let mut s = s;
        s.migrate().unwrap();
        assert_eq!(s.user_version().unwrap(), 3);
        s.conn.pragma_update(None, "user_version", 9).unwrap();
        assert!(matches!(s.migrate(), Err(StoreError::TooNew(9))));
    }

    #[test]
    fn acumula_aceptadas_y_deshechas() {
        let mut s = Store::open_in_memory().unwrap();
        s.record(&corr("camion", "camión", Outcome::Accepted))
            .unwrap();
        s.record(&corr("camion", "camión", Outcome::Accepted))
            .unwrap();
        s.record(&corr("Camion", "camión", Outcome::Undone))
            .unwrap();
        let st = s.stats(5).unwrap();
        assert_eq!((st.corrections, st.accepted, st.undone), (1, 2, 1));
        assert_eq!(st.top_undone, vec![("camion".into(), "camión".into(), 1)]);
    }

    #[test]
    fn filtro_de_privacidad() {
        for bad in [
            "abc123",
            "a@b.com",
            "www.x.com",
            "aBcD",
            "x",
            "zzzz",
            "hola mundo",
            "bcdfg",
            "",
            "https://a.b",
        ] {
            assert_eq!(normalize(bad, 2), None, "{bad:?}");
        }
        assert_eq!(normalize("Camion", 2).as_deref(), Some("camion"));
        assert_eq!(normalize("CAMION", 2).as_deref(), Some("camion"));
        assert_eq!(normalize("camión", 2).as_deref(), Some("camión"));
        assert_eq!(normalize("ab", 3), None);

        let mut s = Store::open_in_memory().unwrap();
        let n = s
            .record_batch(&[
                corr("camion", "camion", Outcome::Accepted), // iguales
                corr("hola mundo", "hola", Outcome::Accepted),
                Record::Unknown { word: "x9".into() },
                Record::Unknown {
                    word: "blorfa".into(),
                },
            ])
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(s.stats(5).unwrap().unknown, 1);
    }

    #[test]
    fn purga_por_edad_y_por_tope() {
        let mut s = Store::open_in_memory().unwrap();
        s.conn
            .execute(
                "INSERT INTO unknown_words VALUES('vieja', 1, 10, 10), ('usada', 5, 10, 10)",
                [],
            )
            .unwrap();
        s.purge(today()).unwrap();
        let st = s.stats(5).unwrap();
        assert_eq!(st.top_unknown, vec![("usada".into(), 5)]);

        let tx = s.conn.transaction().unwrap();
        for i in 0..(MAX_ROWS + 100) {
            tx.execute(
                "INSERT INTO corrections VALUES(?1, 'x', 1, 1, 0, ?2)",
                params![format!("w{i}"), today() - 1],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        s.purge(today()).unwrap();
        assert_eq!(s.stats(1).unwrap().corrections as i64, MAX_ROWS * 9 / 10);
    }

    #[test]
    fn clear_deja_todo_a_cero() {
        let mut s = Store::open_in_memory().unwrap();
        s.record(&corr("camion", "camión", Outcome::Accepted))
            .unwrap();
        s.record(&Record::Unknown {
            word: "zxqwv".into(),
        })
        .unwrap();
        s.clear().unwrap();
        assert_eq!(s.stats(5).unwrap(), Stats::default());
    }

    #[test]
    fn archivo_corrupto_se_aparta() {
        let dir = std::env::temp_dir().join(format!("esgram-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("learn.db");
        std::fs::write(
            &path,
            b"esto no es sqlite, ni de lejos, pero ocupa bastante lugar......",
        )
        .unwrap();
        let mut s = Store::open(&path).unwrap();
        s.record(&corr("camion", "camión", Outcome::Accepted))
            .unwrap();
        drop(s);
        assert!(dir.join("learn.db.corrupt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn learned_y_forget_sobre_la_base() {
        let mut s = Store::open_in_memory().unwrap();
        for _ in 0..2 {
            s.record(&corr("camion", "camión", Outcome::Undone))
                .unwrap();
        }
        let l = s.learned(&Thresholds::default()).unwrap();
        assert_eq!(l.exceptions, vec![("camion".into(), "camión".into())]);
        assert_eq!(s.forget("Camion").unwrap(), 1);
        assert!(
            s.learned(&Thresholds::default())
                .unwrap()
                .exceptions
                .is_empty()
        );
    }

    #[test]
    fn la_purga_conserva_las_excepciones_vivas() {
        let mut s = Store::open_in_memory().unwrap();
        for _ in 0..2 {
            s.record(&corr("camion", "camión", Outcome::Undone))
                .unwrap();
        }
        // Lo más antiguo es la excepción: aun así la purga borra primero lo demás.
        s.conn
            .execute("UPDATE corrections SET last_ts = 0", [])
            .unwrap();
        let tx = s.conn.transaction().unwrap();
        for i in 0..20_100 {
            tx.execute(
                "INSERT INTO corrections(typed, fixed, kind, accepted, undone, last_ts)
                 VALUES(?1, 'x', 1, 1, 0, 100)",
                params![format!("w{i}")],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        s.purge(100).unwrap();
        let l = s.learned(&Thresholds::default()).unwrap();
        assert_eq!(l.exceptions.len(), 1);
    }

    #[test]
    fn migra_de_v1_a_v2_sin_perder_datos() {
        let path = std::env::temp_dir().join(format!("esgram-mig-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE corrections(
                    typed TEXT NOT NULL, fixed TEXT NOT NULL, kind INTEGER NOT NULL,
                    accepted INTEGER NOT NULL DEFAULT 0, undone INTEGER NOT NULL DEFAULT 0,
                    last_ts INTEGER NOT NULL, PRIMARY KEY(typed, fixed, kind)) WITHOUT ROWID;
                 CREATE TABLE unknown_words(
                    word TEXT PRIMARY KEY, count INTEGER NOT NULL,
                    first_ts INTEGER NOT NULL, last_ts INTEGER NOT NULL) WITHOUT ROWID;
                 CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
                 INSERT INTO corrections VALUES('camion','camión',1,3,0,100);
                 PRAGMA user_version = 1;",
            )
            .unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.user_version().unwrap(), 3);
        assert_eq!(s.stats(5).unwrap().corrections, 1);
        drop(s);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn bigramas_cuentan_dias_y_olvidar_los_borra() {
        let mut s = Store::open_in_memory().unwrap();
        let rec = |o| Record::Context {
            prev: "todo".into(),
            typed: "esta".into(),
            form: "está".into(),
            outcome: o,
        };
        for _ in 0..3 {
            s.record(&rec(Outcome::Accepted)).unwrap();
        }
        s.conn
            .execute("UPDATE bigrams SET last_ts = last_ts - 1", [])
            .unwrap();
        s.record(&rec(Outcome::Accepted)).unwrap();
        let l = s.learned(&Thresholds::default()).unwrap();
        assert_eq!(l.ctx_auto.len(), 1, "4 elecciones en 2 días");
        assert!(s.forget("todo").unwrap() >= 1);
        assert!(
            s.learned(&Thresholds::default())
                .unwrap()
                .ctx_order
                .is_empty()
        );
    }
}
