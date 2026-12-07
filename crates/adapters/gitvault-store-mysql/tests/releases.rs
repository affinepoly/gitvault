//! Releases and release assets against a real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql --test releases -- --ignored --test-threads=1`
//! The database must be disposable: the release tables are recreated.

use gitvault_core::ids::RepoId;
use gitvault_core::StorageError;
use gitvault_release_assets::{AssetState, AssetStore, ReleaseAsset};
use gitvault_store_mysql::releases::{MysqlAssetStore, MysqlReleaseStore, ReleaseRow};

mod common;

const RELEASES: &str = include_str!("../../../../schemas/repositories/0003_releases.sql");
const ASSETS: &str = include_str!("../../../../schemas/asset_objects/0001_release_assets.sql");

async fn fresh_pool() -> sqlx::MySqlPool {
    let pool = common::connect().await;
    common::reset(&pool, &[RELEASES, ASSETS]).await;
    pool
}

fn release(repo: u64, tag: &str) -> ReleaseRow {
    ReleaseRow {
        id: 0,
        repository_id: repo,
        tag_name: tag.into(),
        pending_tag: None,
        target_commitish: Some("main".into()),
        name: Some(format!("Release {tag}")),
        body: Some("notes".into()),
        draft: false,
        prerelease: false,
        author_id: 7,
        created_at: 1_700_000_000,
        updated_at: 1_700_000_100,
        published_at: Some(1_700_000_100),
    }
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn releases_round_trip_with_latest() {
    let store = MysqlReleaseStore::new(fresh_pool().await);
    let a = store.insert(release(1, "v1.0.0")).await.unwrap();
    assert!(a.id > 0);
    assert_eq!(store.get(1, a.id).await.unwrap().unwrap(), a);
    assert!(store.get(2, a.id).await.unwrap().is_none(), "another repository");
    assert_eq!(store.insert(release(1, "v1.0.0")).await, Err(StorageError::Conflict { table: "releases" }));
    store.insert(release(2, "v1.0.0")).await.unwrap();

    // A draft: placeholder tag, pending tag, no publication time.
    let draft = ReleaseRow {
        tag_name: "untagged-0123abcd".into(),
        pending_tag: Some("v2.0.0".into()),
        draft: true,
        published_at: None,
        ..release(1, "")
    };
    let mut d = store.insert(draft).await.unwrap();
    assert_eq!(store.list(1).await.unwrap().iter().map(|r| r.id).collect::<Vec<_>>(), [a.id, d.id]);
    assert_eq!(store.get(1, d.id).await.unwrap().unwrap(), d);

    // Publish it.
    d.draft = false;
    d.tag_name = "v2.0.0".into();
    d.pending_tag = None;
    d.published_at = Some(1_700_000_500);
    d.updated_at = 1_700_000_500;
    store.update(&d).await.unwrap();
    assert_eq!(store.get(1, d.id).await.unwrap().unwrap(), d);
    let missing = ReleaseRow { id: d.id + 100, ..d.clone() };
    assert!(store.update(&missing).await.is_err());

    assert_eq!(store.latest_id(1).await.unwrap(), None);
    store.set_latest_id(1, Some(a.id)).await.unwrap();
    store.set_latest_id(1, Some(d.id)).await.unwrap();
    assert_eq!(store.latest_id(1).await.unwrap(), Some(d.id));
    assert!(store.delete(1, d.id).await.unwrap());
    assert_eq!(store.latest_id(1).await.unwrap(), None, "deleting the release clears the marker");
    assert!(!store.delete(1, d.id).await.unwrap());
    store.set_latest_id(1, Some(a.id)).await.unwrap();
    store.set_latest_id(1, None).await.unwrap();
    assert_eq!(store.latest_id(1).await.unwrap(), None);
}

fn asset(release_id: u64, name: &str) -> ReleaseAsset {
    ReleaseAsset {
        id: 0,
        repo: RepoId::new(1).unwrap(),
        release_id,
        name: name.into(),
        label: None,
        content_type: "application/zip".into(),
        size: 3,
        state: AssetState::Starter,
        digest: None,
        blob_oid: None,
        uploader_id: 7,
        downloads: 0,
        created_at: 1_700_000_000,
        updated_at: 1_700_000_000,
    }
}

#[tokio::test]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn assets_round_trip() {
    let store = MysqlAssetStore::new(fresh_pool().await);
    let repo = RepoId::new(1).unwrap();
    let mut a = store.insert(asset(10, "bin.zip"), None).await.unwrap();
    assert!(a.id > 0);
    assert_eq!(store.get(repo, a.id).await.unwrap().unwrap(), a);
    assert!(store.get(RepoId::new(2).unwrap(), a.id).await.unwrap().is_none());
    assert_eq!(store.insert(asset(10, "bin.zip"), None).await, Err(StorageError::Conflict { table: "release_assets" }));

    // Uploaded: state, digest and blob.
    a.state = AssetState::Uploaded;
    a.digest = Some("sha256:abc".into());
    a.blob_oid = Some("abc".into());
    a.label = Some("Binary".into());
    a.updated_at = 1_700_000_050;
    store.update(a.clone(), None).await.unwrap();
    assert_eq!(store.get(repo, a.id).await.unwrap().unwrap(), a);
    assert!(store.blob_in_use("abc").await.unwrap());
    store.record_download(repo, a.id).await.unwrap();
    store.record_download(repo, a.id).await.unwrap();
    assert_eq!(store.get(repo, a.id).await.unwrap().unwrap().downloads, 2);

    // A same-named upload replaces the old row in one transaction.
    let b = store.insert(asset(10, "bin.zip"), Some(a.id)).await.unwrap();
    assert!(store.get(repo, a.id).await.unwrap().is_none());
    let c = store.insert(asset(10, "notes.txt"), None).await.unwrap();
    assert_eq!(store.list_for_release(repo, 10).await.unwrap().iter().map(|x| x.id).collect::<Vec<_>>(), [b.id, c.id]);
    assert!(!store.blob_in_use("abc").await.unwrap());

    assert!(store.delete(repo, c.id).await.unwrap());
    assert!(!store.delete(repo, c.id).await.unwrap());
    store.insert(asset(11, "other.zip"), None).await.unwrap();
    let gone = store.delete_for_release(repo, 10).await.unwrap();
    assert_eq!(gone.iter().map(|x| x.id).collect::<Vec<_>>(), [b.id]);
    assert!(store.list_for_release(repo, 10).await.unwrap().is_empty());
    assert_eq!(store.list_for_release(repo, 11).await.unwrap().len(), 1);
}
