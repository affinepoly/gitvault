use futures_util::StreamExt;

use super::*;

const HELLO_OID: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

struct Chunks(Vec<&'static [u8]>);

impl ByteSource for Chunks {
    fn next_chunk(&mut self) -> impl Future<Output = Result<Option<Bytes>, io::Error>> + Send + '_ {
        let next = if self.0.is_empty() { None } else { Some(Bytes::from_static(self.0.remove(0))) };
        std::future::ready(Ok(next))
    }
}

async fn read_all(r: BlobRead) -> Vec<u8> {
    let mut out = Vec::new();
    let mut body = r.body;
    while let Some(c) = body.next().await {
        out.extend_from_slice(&c.unwrap());
    }
    out
}

fn opts(max: u64) -> PutOptions {
    PutOptions { max_size: max, ..Default::default() }
}

async fn exercise<S: BlobStore>(s: &S) {
    let ns = Namespace::ReleaseAssets;
    let got = s.put(ns, Chunks(vec![b"hel", b"lo"]), opts(100)).await.unwrap();
    assert_eq!(got, StoredBlob { oid: HELLO_OID.into(), size: 5 });
    assert_eq!(s.stat(ns, HELLO_OID).await.unwrap(), Some(5));
    assert_eq!(s.stat(ns, &HELLO_OID.to_uppercase()).await.unwrap(), Some(5));
    // Namespaces are separate.
    assert_eq!(s.stat(Namespace::Lfs, HELLO_OID).await.unwrap(), None);
    assert_eq!(read_all(s.open(ns, HELLO_OID).await.unwrap().unwrap()).await, b"hello");
    // Storing again is fine.
    s.put(ns, OneChunk::new("hello"), opts(100)).await.unwrap();

    // Limits.
    assert!(matches!(s.put(ns, OneChunk::new("hello"), opts(4)).await, Err(BlobError::TooLarge { limit: 4 })));
    let o = PutOptions { max_size: 100, expected_size: Some(6), expected_oid: None };
    assert!(matches!(s.put(ns, OneChunk::new("hello"), o).await, Err(BlobError::SizeMismatch { expected: 6, actual: 5 })));
    let o = PutOptions { max_size: 100, expected_size: Some(5), expected_oid: Some("a".repeat(64)) };
    assert!(matches!(s.put(Namespace::Lfs, OneChunk::new("hello"), o).await, Err(BlobError::DigestMismatch { .. })));
    assert_eq!(s.stat(Namespace::Lfs, HELLO_OID).await.unwrap(), None);
    let o = PutOptions { max_size: 100, expected_size: None, expected_oid: Some("../x".into()) };
    assert!(matches!(s.put(ns, OneChunk::new("hello"), o).await, Err(BlobError::InvalidOid)));
    assert!(matches!(s.stat(ns, "../../etc/passwd").await, Err(BlobError::InvalidOid)));

    assert!(s.delete(ns, HELLO_OID).await.unwrap());
    assert!(!s.delete(ns, HELLO_OID).await.unwrap());
    assert!(s.open(ns, HELLO_OID).await.unwrap().is_none());
}

#[tokio::test]
async fn memory_store() {
    exercise(&MemBlobStore::default()).await;
}

#[tokio::test]
async fn local_store() {
    let dir = tempfile::tempdir().unwrap();
    let s = LocalFsBlobStore::new(dir.path());
    exercise(&s).await;
    // Content-addressed layout, no temporary files left behind.
    s.put(Namespace::Lfs, OneChunk::new("hello"), opts(100)).await.unwrap();
    let p = dir.path().join("lfs/2c/f2").join(HELLO_OID);
    assert_eq!(std::fs::read(p).unwrap(), b"hello");
    let tmp: Vec<_> = std::fs::read_dir(dir.path().join("lfs/tmp")).unwrap().collect();
    assert!(tmp.is_empty());
    let tmp: Vec<_> = std::fs::read_dir(dir.path().join("release-assets/tmp")).unwrap().collect();
    assert!(tmp.is_empty());
}

#[tokio::test]
async fn local_store_streams_large_blobs_in_chunks() {
    let dir = tempfile::tempdir().unwrap();
    let s = LocalFsBlobStore::new(dir.path());
    let data = vec![7u8; 200 * 1024];
    let got = s.put(Namespace::Lfs, OneChunk::new(data.clone()), opts(1 << 20)).await.unwrap();
    let r = s.open(Namespace::Lfs, &got.oid).await.unwrap().unwrap();
    assert_eq!(r.size, data.len() as u64);
    assert_eq!(read_all(r).await, data);
}
