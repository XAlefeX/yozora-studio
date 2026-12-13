//! Armazenamento do librqbit só em RAM: guarda as peças que chegam (nada no
//! disco) e libera tudo quando o torrent sai da sessão. O mapa de peças é
//! compartilhado com o `StreamEngine` para o botão "Manter na biblioteca".

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

use librqbit::storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage};
use librqbit::{ManagedTorrentShared, TorrentMetadata};

/// Peças em memória, indexadas pelo número da peça no torrent.
#[derive(Default)]
pub struct SharedPieces {
    pub piece_len: AtomicU64,
    pub map: RwLock<HashMap<u64, Box<[u8]>>>,
    pub allocated: AtomicU64,
}

pub struct MemoryStorage {
    piece_len: u64,
    file_offsets: Vec<u64>,
    pieces: Arc<SharedPieces>,
}

impl MemoryStorage {
    pub fn new(piece_len: u64, file_offsets: Vec<u64>, pieces: Arc<SharedPieces>) -> Self {
        pieces.piece_len.store(piece_len, Ordering::Relaxed);
        Self { piece_len, file_offsets, pieces }
    }

    /// Bytes de RAM alocados agora.
    #[cfg(test)]
    pub fn allocated_bytes(&self) -> u64 {
        self.pieces.allocated.load(Ordering::Relaxed)
    }
}

impl MemoryStorage {
    fn absolute(&self, file_id: usize, offset: u64) -> anyhow::Result<u64> {
        let base = self
            .file_offsets
            .get(file_id)
            .copied()
            .ok_or_else(|| anyhow::anyhow!("arquivo {file_id} não existe no torrent"))?;
        Ok(base + offset)
    }
}

impl TorrentStorage for MemoryStorage {
    fn pread_exact(&self, file_id: usize, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
        let mut abs = self.absolute(file_id, offset)?;
        let map = self.pieces.map.read().map_err(|_| anyhow::anyhow!("mapa de peças travado"))?;
        let mut done = 0usize;
        while done < buf.len() {
            let piece = abs / self.piece_len;
            let off = (abs % self.piece_len) as usize;
            let n = (buf.len() - done).min(self.piece_len as usize - off);
            let bytes = map
                .get(&piece)
                .ok_or_else(|| anyhow::anyhow!("peça {piece} ainda não está na memória"))?;
            buf[done..done + n].copy_from_slice(&bytes[off..off + n]);
            done += n;
            abs += n as u64;
        }
        Ok(())
    }

    fn pwrite_all(&self, file_id: usize, offset: u64, buf: &[u8]) -> anyhow::Result<()> {
        let mut abs = self.absolute(file_id, offset)?;
        let mut map = self.pieces.map.write().map_err(|_| anyhow::anyhow!("mapa de peças travado"))?;
        let mut done = 0usize;
        while done < buf.len() {
            let piece = abs / self.piece_len;
            let off = (abs % self.piece_len) as usize;
            let n = (buf.len() - done).min(self.piece_len as usize - off);
            let bytes = map.entry(piece).or_insert_with(|| {
                self.pieces.allocated.fetch_add(self.piece_len, Ordering::Relaxed);
                vec![0u8; self.piece_len as usize].into_boxed_slice()
            });
            bytes[off..off + n].copy_from_slice(&buf[done..done + n]);
            done += n;
            abs += n as u64;
        }
        Ok(())
    }

    fn remove_file(&self, _file_id: usize, _filename: &Path) -> anyhow::Result<()> {
        Ok(())
    }

    fn remove_directory_if_empty(&self, _path: &Path) -> anyhow::Result<()> {
        Ok(())
    }

    fn ensure_file_length(&self, _file_id: usize, _length: u64) -> anyhow::Result<()> {
        Ok(())
    }

    fn take(&self) -> anyhow::Result<Box<dyn TorrentStorage>> {
        Ok(Box::new(MemoryStorage {
            piece_len: self.piece_len,
            file_offsets: self.file_offsets.clone(),
            pieces: Arc::clone(&self.pieces),
        }))
    }

    fn init(&mut self, _shared: &ManagedTorrentShared, _metadata: &TorrentMetadata) -> anyhow::Result<()> {
        Ok(())
    }
}

/// Fábrica por stream: o mesmo `SharedPieces` fica acessível ao engine.
#[derive(Clone, Default)]
pub struct MemoryStorageFactory {
    pub pieces: Arc<SharedPieces>,
}

impl StorageFactory for MemoryStorageFactory {
    type Storage = MemoryStorage;

    fn create(&self, _shared: &ManagedTorrentShared, metadata: &TorrentMetadata) -> anyhow::Result<MemoryStorage> {
        let piece_len = metadata.lengths().default_piece_length() as u64;
        let offsets = metadata.file_infos.iter().map(|f| f.offset_in_torrent).collect();
        Ok(MemoryStorage::new(piece_len, offsets, Arc::clone(&self.pieces)))
    }

    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_storage_roundtrip() {
        let pieces = Arc::new(SharedPieces::default());
        // peças de 16 bytes; arquivo 0 em [0,40), arquivo 1 em [40, …)
        let st = MemoryStorage::new(16, vec![0, 40], Arc::clone(&pieces));
        st.pwrite_all(1, 0, b"hello").unwrap(); // absoluto 40 → peça 2, offset 8
        let mut out = [0u8; 5];
        st.pread_exact(1, 0, &mut out).unwrap();
        assert_eq!(&out, b"hello");
        // escrita atravessando a fronteira entre as peças 0 e 1
        st.pwrite_all(0, 14, b"ABCD").unwrap();
        let mut cross = [0u8; 4];
        st.pread_exact(0, 14, &mut cross).unwrap();
        assert_eq!(&cross, b"ABCD");
        assert_eq!(st.allocated_bytes(), 3 * 16, "só as peças tocadas ocupam RAM");
        let mut missing = [0u8; 4];
        assert!(st.pread_exact(0, 100, &mut missing).is_err(), "peça que não chegou é erro, não lixo");
    }
}
