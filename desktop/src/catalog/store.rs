//! This computer's smart folders and collections, kept in the state
//! directory (`library.json`). A smart folder keeps its query and is read
//! again from the system's index or a walk each time it opens; a collection
//! keeps the paths someone picked and follows renames made in BoxBox.

use serde::{Deserialize, Serialize};

use super::{Collection, Query, SmartFolder};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalCollection {
    pub id: String,
    pub name: String,
    /// Virtual paths, in the order they were added.
    pub paths: Vec<String>,
}

impl LocalCollection {
    pub fn summary(&self) -> Collection {
        Collection { id: self.id.clone(), name: self.name.clone(), count: self.paths.len(), cover: Vec::new() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Library {
    pub smart_folders: Vec<SmartFolder>,
    pub collections: Vec<LocalCollection>,
}

/// A fresh id, unique among this computer's saved items.
fn new_id() -> String {
    let mut random = [0u8; 8];
    // The clock only stands in if the system has no randomness, which no
    // other part of the app survives either.
    if getrandom::fill(&mut random).is_err() {
        random = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos().to_le_bytes()[..8].try_into().unwrap_or_default();
    }
    hex::encode(random)
}

impl Library {
    /// Only a missing library may start empty. Never overwrite one we could not read.
    pub fn load() -> anyhow::Result<Self> {
        match std::fs::read(crate::persist::LIBRARY.path()) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind()==std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).unwrap_or_default()
    }

    pub fn add_smart_folder(&mut self, name: String, query: Query) -> SmartFolder {
        let folder = SmartFolder { id: new_id(), name, query, count: 0, cover: Vec::new() };
        self.smart_folders.push(folder.clone());
        folder
    }

    pub fn smart_folder(&self, id: &str) -> Option<&SmartFolder> {
        self.smart_folders.iter().find(|folder| folder.id == id)
    }

    pub fn add_collection(&mut self, name: String, paths: Vec<String>) -> Collection {
        let mut collection = LocalCollection { id: new_id(), name, paths: Vec::new() };
        add_unique(&mut collection.paths, paths);
        let summary = collection.summary();
        self.collections.push(collection);
        summary
    }

    pub fn collection(&self, id: &str) -> Option<&LocalCollection> {
        self.collections.iter().find(|collection| collection.id == id)
    }

    /// Adds `paths` to a collection, each once; says how many were new.
    pub fn add_to_collection(&mut self, id: &str, paths: Vec<String>) -> Option<usize> {
        let collection = self.collections.iter_mut().find(|collection| collection.id == id)?;
        let before = collection.paths.len();
        add_unique(&mut collection.paths, paths);
        Some(collection.paths.len() - before)
    }

    pub fn remove_from_collection(&mut self, id: &str, paths: &[String]) -> bool {
        let Some(collection) = self.collections.iter_mut().find(|collection| collection.id == id) else { return false };
        collection.paths.retain(|path| !paths.contains(path));
        true
    }

    pub fn rename(&mut self, id: &str, name: String) -> bool {
        if let Some(folder) = self.smart_folders.iter_mut().find(|folder| folder.id == id) {
            folder.name = name;
            return true;
        }
        if let Some(collection) = self.collections.iter_mut().find(|collection| collection.id == id) {
            collection.name = name;
            return true;
        }
        false
    }

    pub fn delete(&mut self, id: &str) -> bool {
        let before = self.smart_folders.len() + self.collections.len();
        self.smart_folders.retain(|folder| folder.id != id);
        self.collections.retain(|collection| collection.id != id);
        before != self.smart_folders.len() + self.collections.len()
    }

    /// Resolve every path against the original names so a swap only moves it once.
    pub fn follow_moves(&mut self, moves: &[(String,String)]) {
        let renamed: std::collections::HashMap<&str,&str> = moves.iter().map(|(a,b)|(a.as_str(),b.as_str())).collect();
        for path in self.collections.iter_mut().flat_map(|collection| &mut collection.paths) {
            let mut parent = path.as_str();
            loop {
                if let Some(to) = renamed.get(parent) {
                    *path = format!("{to}{}", &path[parent.len()..]);
                    break;
                }
                let Some((above, _)) = parent.rsplit_once('/') else {break};
                parent = above;
            }
        }
    }

}

fn add_unique(paths: &mut Vec<String>, added: Vec<String>) {
    for path in added {
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_collection_keeps_each_pick_once_and_follows_renames() {
        let mut library = Library::default();
        let picks = library.add_collection("Wedding picks".into(), vec!["home/a.jpg".into(), "home/a.jpg".into(), "home/Trip/b.jpg".into()]);
        assert_eq!(picks.count, 2);
        assert_eq!(library.add_to_collection(&picks.id, vec!["home/a.jpg".into(), "home/c.jpg".into()]), Some(1));
        library.follow_moves(&[
            ("home/Tri".into(),"home/x".into()),
            ("home/Trip".into(),"home/Lisbon".into()),
            ("home/a.jpg".into(),"home/first.jpg".into()),
            ("home/first.jpg".into(),"home/a.jpg".into()),
        ]);
        assert_eq!(library.collection(&picks.id).unwrap().paths, ["home/first.jpg", "home/Lisbon/b.jpg", "home/c.jpg"]);
        assert!(library.remove_from_collection(&picks.id, &["home/c.jpg".into()]));
        assert_eq!(library.collection(&picks.id).unwrap().summary().count, 2);
    }

    #[test]
    fn saved_items_rename_delete_and_survive_a_reload() {
        let mut library = Library::default();
        let folder = library.add_smart_folder("December photos".into(), Query::media(&[super::super::Kind::Image], Vec::new()));
        let collection = library.add_collection("Tax".into(), Vec::new());
        assert_ne!(folder.id, collection.id);
        assert!(library.rename(&folder.id, "Winter".into()));
        let reloaded: Library = serde_json::from_slice(&library.encode()).unwrap();
        assert_eq!(reloaded, library);
        assert_eq!(reloaded.smart_folder(&folder.id).unwrap().name, "Winter");
        assert!(library.delete(&collection.id));
        assert!(!library.delete(&collection.id));
        assert!(library.collections.is_empty());
    }
}
