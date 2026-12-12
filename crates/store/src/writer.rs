//! Hilo escritor: el bucle del hook nunca toca el disco. Los registros viajan por un canal
//! acotado y se guardan en lotes (64 registros o 2 s desde el primero).

use crate::{Learned, Record, Store, StoreError, Thresholds};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const QUEUE: usize = 1024;
const BATCH: usize = 64;
const MAX_WAIT: Duration = Duration::from_secs(2);

enum Msg {
    Record(Record),
    Clear,
    Thresholds(Thresholds),
    Flush(SyncSender<()>),
}

/// Extremo de envío: barato de clonar, nunca bloquea.
#[derive(Clone)]
pub struct WriterHandle {
    tx: SyncSender<Msg>,
}

impl WriterHandle {
    /// Encola un registro; con la cola llena lo descarta (se pierde una señal, no una tecla).
    pub fn send(&self, record: Record) {
        if let Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) =
            self.tx.try_send(Msg::Record(record))
        {
            // descartado a propósito
        }
    }

    /// Pide borrar todo lo aprendido (la base se abre si hace falta).
    pub fn clear(&self) {
        let _ = self.tx.send(Msg::Clear);
    }

    /// Cambia los umbrales de lo aprendido y recalcula el perfil.
    pub fn set_thresholds(&self, t: Thresholds) {
        let _ = self.tx.try_send(Msg::Thresholds(t));
    }

    /// Espera a que lo encolado hasta ahora esté en disco (para tests y CLI).
    pub fn flush(&self) {
        let (ack_tx, ack_rx) = sync_channel(0);
        if self.tx.send(Msg::Flush(ack_tx)).is_ok() {
            let _ = ack_rx.recv_timeout(Duration::from_secs(5));
        }
    }
}

pub struct Writer {
    handle: Option<WriterHandle>,
    thread: Option<JoinHandle<()>>,
}

impl Writer {
    /// Arranca el hilo. La base se abre al llegar el primer mensaje: si nunca se aprende, el
    /// archivo no se crea. `on_error` se llama como mucho una vez.
    pub fn spawn(path: PathBuf, on_error: impl Fn(StoreError) + Send + 'static) -> Self {
        Self::spawn_with(path, on_error, |_| {}, Thresholds::default())
    }

    /// Como `spawn`, y además calcula el perfil personal (`on_learned`) al arrancar (si la base
    /// ya existe), tras cada lote, tras borrar y cuando otro proceso modifica el archivo.
    pub fn spawn_with(
        path: PathBuf,
        on_error: impl Fn(StoreError) + Send + 'static,
        on_learned: impl Fn(Learned) + Send + 'static,
        thresholds: Thresholds,
    ) -> Self {
        let (tx, rx) = sync_channel(QUEUE);
        let thread = std::thread::Builder::new()
            .name("esgram-learn".into())
            .spawn(move || run(&path, &rx, &on_error, &on_learned, thresholds))
            .ok();
        Self {
            handle: Some(WriterHandle { tx }),
            thread,
        }
    }

    pub fn handle(&self) -> WriterHandle {
        self.handle.clone().expect("el escritor sigue vivo")
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        // Soltar el extremo propio no basta si hay clones: los mensajes `Flush` no se esperan.
        drop(self.handle.take());
        if let Some(thread) = self.thread.take() {
            // Los clones de `WriterHandle` aún vivos mantienen el canal abierto; el hilo termina
            // en cuanto se sueltan todos. Se espera un tiempo acotado para no colgar la salida.
            let deadline = Instant::now() + Duration::from_secs(3);
            while !thread.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
            if thread.is_finished() {
                let _ = thread.join();
            }
        }
    }
}

/// Cada cuánto se mira si otro proceso (el CLI) modificó la base.
const EXTERNAL_CHECK: Duration = Duration::from_secs(30);

fn run(
    path: &Path,
    rx: &Receiver<Msg>,
    on_error: &dyn Fn(StoreError),
    on_learned: &dyn Fn(Learned),
    mut thresholds: Thresholds,
) {
    let mut store: Option<Store> = None;
    let mut failed = false;
    let mut batch: Vec<Record> = Vec::new();
    let mut first_at: Option<Instant> = None;
    let mut seen_version: Option<i64> = None;
    // Al arrancar solo se abre una base que ya existe: no se crea hasta que haya algo que guardar.
    if path.exists()
        && let Ok(s) = Store::open(path)
    {
        if let Ok(l) = s.learned(&thresholds) {
            on_learned(l);
        }
        seen_version = s.data_version().ok();
        store = Some(s);
    }

    let open = |store: &mut Option<Store>, failed: &mut bool| -> bool {
        if store.is_none() && !*failed {
            match Store::open(path) {
                Ok(s) => *store = Some(s),
                Err(e) => {
                    *failed = true;
                    on_error(e);
                }
            }
        }
        store.is_some()
    };
    let flush = |store: &mut Option<Store>,
                 batch: &mut Vec<Record>,
                 failed: &mut bool,
                 thresholds: &Thresholds| {
        if batch.is_empty() {
            return;
        }
        if let Some(s) = store.as_mut() {
            match s.record_batch(batch) {
                Ok(_) => {
                    if let Ok(l) = s.learned(thresholds) {
                        on_learned(l);
                    }
                }
                Err(e) if !*failed => {
                    *failed = true;
                    on_error(e);
                }
                Err(_) => {}
            }
        }
        batch.clear();
    };

    loop {
        let timeout = first_at.map_or(EXTERNAL_CHECK, |t| MAX_WAIT.saturating_sub(t.elapsed()));
        match rx.recv_timeout(timeout) {
            Ok(Msg::Record(r)) => {
                if open(&mut store, &mut failed) {
                    first_at.get_or_insert_with(Instant::now);
                    batch.push(r);
                    if batch.len() >= BATCH {
                        flush(&mut store, &mut batch, &mut failed, &thresholds);
                        first_at = None;
                    }
                }
            }
            Ok(Msg::Clear) => {
                batch.clear();
                first_at = None;
                if open(&mut store, &mut failed)
                    && let Some(s) = store.as_mut()
                {
                    match s.clear() {
                        Ok(()) => on_learned(Learned::default()),
                        Err(e) => on_error(e),
                    }
                }
            }
            Ok(Msg::Thresholds(t)) => {
                thresholds = t;
                if let Some(s) = store.as_ref()
                    && let Ok(l) = s.learned(&thresholds)
                {
                    on_learned(l);
                }
            }
            Ok(Msg::Flush(ack)) => {
                flush(&mut store, &mut batch, &mut failed, &thresholds);
                first_at = None;
                let _ = ack.send(());
            }
            Err(RecvTimeoutError::Timeout) => {
                flush(&mut store, &mut batch, &mut failed, &thresholds);
                first_at = None;
                // ¿Otro proceso tocó la base (p. ej. `esgram-cli olvidar`)? Se recalcula.
                if let Some(s) = store.as_ref()
                    && let Ok(v) = s.data_version()
                    && seen_version != Some(v)
                {
                    seen_version = Some(v);
                    if let Ok(l) = s.learned(&thresholds) {
                        on_learned(l);
                    }
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                flush(&mut store, &mut batch, &mut failed, &thresholds);
                break;
            }
        }
    }
}

/// Borra el archivo de la base sin abrirla (para «borrar lo aprendido» desde el CLI).
pub fn delete_files(path: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        let mut p = path.as_os_str().to_owned();
        p.push(suffix);
        let _ = std::fs::remove_file(PathBuf::from(p));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Kind, Outcome};

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("esgram-w-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("learn.db")
    }

    fn rec() -> Record {
        Record::Correction {
            typed: "camion".into(),
            fixed: "camión".into(),
            kind: Kind::Auto,
            outcome: Outcome::Accepted,
        }
    }

    #[test]
    fn no_crea_el_archivo_si_no_hay_nada_que_guardar() {
        let path = tmp("vacio");
        let w = Writer::spawn(path.clone(), |_| {});
        drop(w);
        assert!(!path.exists());
    }

    #[test]
    fn guarda_al_soltarse_y_clear_borra() {
        let path = tmp("guarda");
        let w = Writer::spawn(path.clone(), |e| panic!("{e}"));
        let h = w.handle();
        for _ in 0..3 {
            h.send(rec());
        }
        drop(h);
        drop(w); // vacía el lote y cierra
        let s = Store::open(&path).unwrap();
        assert_eq!(s.stats(5).unwrap().accepted, 3);
        drop(s);

        let w = Writer::spawn(path.clone(), |e| panic!("{e}"));
        let h = w.handle();
        h.clear();
        h.flush();
        let s = Store::open(&path).unwrap();
        assert_eq!(s.stats(5).unwrap().corrections, 0);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn con_la_cola_llena_no_bloquea() {
        let (tx, _rx) = sync_channel(1);
        let h = WriterHandle { tx };
        let t = Instant::now();
        for _ in 0..100 {
            h.send(rec());
        }
        assert!(t.elapsed() < Duration::from_millis(500));
    }

    #[test]
    fn calcula_el_perfil_tras_un_lote_y_al_borrar() {
        use std::sync::{Arc, Mutex};
        let path = tmp("perfil");
        let seen: Arc<Mutex<Vec<Learned>>> = Arc::default();
        let sink = Arc::clone(&seen);
        let w = Writer::spawn_with(
            path.clone(),
            |_| {},
            move |l| sink.lock().unwrap().push(l),
            Thresholds::default(),
        );
        assert!(!path.exists(), "arranca sin crear la base");
        let h = w.handle();
        for _ in 0..2 {
            h.send(Record::Correction {
                typed: "camion".into(),
                fixed: "camión".into(),
                kind: Kind::Auto,
                outcome: Outcome::Undone,
            });
        }
        h.flush();
        assert_eq!(
            seen.lock().unwrap().last().unwrap().exceptions,
            vec![("camion".to_string(), "camión".to_string())]
        );
        h.clear();
        h.flush();
        assert!(seen.lock().unwrap().last().unwrap().exceptions.is_empty());
        drop(h);
        drop(w);
    }
}
