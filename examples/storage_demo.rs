use lantern_engine::{
    STORAGE_NS_NOTES, STORAGE_NS_SAVES, StorageBackend, StorageDocument, StorageNamespace,
    StorageProvider, StorageScope,
};

fn main() -> Result<(), String> {
    let storage = StorageProvider::for_app("LanternStorageDemo", StorageScope::UserData)?;
    let saves = StorageNamespace::saves();
    let notes = StorageNamespace::notes();

    storage.write_string(&saves.key("quick.txt")?, "snapshot_version 1\n")?;
    storage.write_string(&notes.key("journal.txt")?, "check the storage backend\n")?;
    let mut settings = StorageDocument::default();
    settings.set("fullscreen", true);
    settings.set("scale", 4);
    settings.save(&storage, &StorageNamespace::settings().key("demo.cfg")?)?;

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
