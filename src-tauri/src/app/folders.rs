//! 资料目录第一层文件名的内存索引。只存名称、大小和时间，不读内容，也不入库。

use std::collections::HashMap;
use std::sync::Arc;

use super::access::containing;
use super::{App, blocking};
use crate::adapters::fs::listing::{Listing, MAX_ENTRIES, first_level};
use crate::adapters::fs::{self, Presence};
use crate::domain::catalog::Root;
use crate::domain::ids::ProjectId;
use crate::domain::location::PathKey;
use crate::error::{AppError, AppResult};

#[derive(Debug, Clone)]
pub(super) struct FolderState {
    pub presence: Presence,
    pub listing: Option<Arc<Listing>>,
}

#[derive(Default)]
pub(super) struct FolderIndex {
    pub listings: HashMap<PathKey, Arc<Listing>>,
    /// 应用启动后还没有完整建立过索引。
    pub ready: bool,
}

impl App {
    /// 重新读取若干资料目录并更新索引。目录不在授权范围内或读不到时只报告状态。
    pub(super) async fn read_folders(
        &self,
        roots: &[Root],
        keys: Vec<PathKey>,
    ) -> AppResult<HashMap<PathKey, FolderState>> {
        let folders: Vec<_> = keys
            .into_iter()
            .map(|key| {
                let root = containing(roots, &key).map(|root| root.key.clone());
                (key, root)
            })
            .collect();
        let states = blocking(move || {
            Ok::<_, AppError>(
                folders
                    .into_iter()
                    .map(|(key, root)| {
                        let state = match root {
                            Some(root) => read_folder(&root, &key),
                            None => FolderState {
                                presence: Presence::Unknown,
                                listing: None,
                            },
                        };
                        (key, state)
                    })
                    .collect::<HashMap<_, _>>(),
            )
        })
        .await?;
        let mut session = self.session.lock().unwrap();
        for (key, state) in &states {
            match &state.listing {
                Some(listing) => session
                    .folders
                    .listings
                    .insert(key.clone(), Arc::clone(listing)),
                None => session.folders.listings.remove(key),
            };
        }
        Ok(states)
    }

    /// 建立全部资料的文件名索引，供搜索使用。
    pub async fn index_materials(&self) -> AppResult<()> {
        self.index(None).await?;
        self.session.lock().unwrap().folders.ready = true;
        Ok(())
    }

    /// 资料有增减后，补上这个项目的文件名。
    pub(super) async fn index_project(&self, project: &ProjectId) -> AppResult<()> {
        self.index(Some(project)).await
    }

    async fn index(&self, project: Option<&ProjectId>) -> AppResult<()> {
        let catalog = self.store.catalog().await?;
        let mut keys: Vec<_> = catalog
            .links
            .into_iter()
            .filter(|link| project.is_none_or(|id| &link.project_id == id))
            .map(|link| link.key)
            .collect();
        keys.sort_unstable();
        keys.dedup();
        self.read_folders(&catalog.roots, keys).await?;
        Ok(())
    }
}

fn read_folder(root: &PathKey, key: &PathKey) -> FolderState {
    let listing = fs::verify(root, key)
        .ok()
        .and_then(|dir| first_level(&dir, MAX_ENTRIES).ok())
        .map(Arc::new);
    FolderState {
        presence: match listing {
            Some(_) => Presence::Present,
            None => fs::presence(root, key),
        },
        listing,
    }
}
