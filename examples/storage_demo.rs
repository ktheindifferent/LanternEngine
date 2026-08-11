use lantern_engine::{
    STORAGE_NS_NOTES, STORAGE_NS_SAVES, StorageBackend, StorageNamespace, StorageProvider,
    StorageScope,
};

fn main() -> Result<(), String> {
    let storage = StorageProvider::for_app("LanternStorageDemo", StorageScope::UserData)?;
    let saves = StorageNamespace::saves();
    let notes = StorageNamespace::notes();

    storage.write_string(&saves.key("quick.txt")?, "snapshot_version 1\n")?;
    storage.write_string(&notes.key("journal.txt")?, "check the storage backend\n")?;

    println!("{}:", STORAGE_NS_SAVES);
    for key in storage.list_keys(STORAGE_NS_SAVES)? {
        println!("  {key}");
    }

    println!("{}:", STORAGE_NS_NOTES);
    for key in storage.list_keys(STORAGE_NS_NOTES)? {
        println!("  {key}");
    }

    Ok(())
}
