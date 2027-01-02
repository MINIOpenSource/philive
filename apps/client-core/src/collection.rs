use crate::{
    dir, get_data,
    page::{local_illustration, Illustration},
};
use anyhow::Result;
use prpr::ext::BLACK_TEXTURE;
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::HashSet,
    fmt::Debug,
    hash::{Hash, Hasher},
};
use uuid::Uuid;

#[derive(Clone, Serialize)]
pub struct ChartRef {
    pub path: String,
}

impl Debug for ChartRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChartRef").field("path", &self.path).finish()
    }
}

impl<'de> Deserialize<'de> for ChartRef {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        #[allow(dead_code)]
        enum CompatChartRef {
            New { path: String },
            Local(String),
            Online(i32, Option<serde_json::Value>),
        }

        let parsed = CompatChartRef::deserialize(deserializer)?;
        Ok(match parsed {
            CompatChartRef::New { path } => Self { path },
            CompatChartRef::Local(local_path) => Self { path: local_path },
            CompatChartRef::Online(id, _) => Self {
                path: format!("download/{id}"),
            },
        })
    }
}

impl ChartRef {
    pub fn new_bare(id: Option<i32>, local_path: Option<&str>) -> Self {
        let path = if let Some(local) = local_path {
            local.to_string()
        } else if let Some(id) = id {
            format!("download/{id}")
        } else {
            panic!("chart ref must have either id or local path");
        };
        Self { path }
    }

    pub fn find_local_path<'a>(&'a self) -> Result<Option<Cow<'a, str>>> {
        let charts = dir::charts()?;
        if std::fs::exists(format!("{charts}/{}", self.path))? {
            return Ok(Some(Cow::Borrowed(&self.path)));
        }
        let Some(id) = self.id() else {
            return Ok(None);
        };
        Ok(get_data().charts.iter().find_map(|it| {
            if it.info.id == Some(id) {
                Some(Cow::Owned(it.local_path.clone()))
            } else {
                None
            }
        }))
    }

    pub fn id(&self) -> Option<i32> {
        self.path.strip_prefix("download/").and_then(|s| s.parse().ok())
    }
}

impl PartialEq for ChartRef {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
    }
}
impl Eq for ChartRef {}

impl Hash for ChartRef {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.path.hash(state);
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub enum CollectionCover {
    Unset,
    /// Kept for backward compatibility when deserializing legacy Phira collection JSON files.
    Online(serde_json::Value),
    LocalChart(String),
}

#[derive(Clone, Serialize, Deserialize)]
pub struct LocalCollection {
    #[serde(default)]
    pub id: Option<i32>,
    pub cover: CollectionCover,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub charts: Vec<ChartRef>,
    #[serde(default)]
    pub is_default: bool,
}

impl LocalCollection {
    pub fn new(name: String) -> Self {
        Self {
            id: None,
            cover: CollectionCover::Unset,
            name,
            description: String::new(),
            charts: Vec::new(),
            is_default: false,
        }
    }

    pub fn cover(&self) -> Illustration {
        let mut cover = self.cover.clone();
        if matches!(cover, CollectionCover::Unset | CollectionCover::Online(_)) {
            if let Some(chart) = self.charts.first() {
                if let Ok(Some(local_path)) = chart.find_local_path() {
                    cover = CollectionCover::LocalChart(local_path.into_owned());
                }
            }
        }
        match cover {
            CollectionCover::Unset | CollectionCover::Online(_) => Illustration::from_done(BLACK_TEXTURE.clone()),
            CollectionCover::LocalChart(path) => local_illustration(path, BLACK_TEXTURE.clone(), false),
        }
    }

    /// Adds or removes `charts` from this local collection and persists to disk.
    /// Returns `true` if the collection was modified.
    pub fn update(mut self, uuid: Uuid, charts: &[ChartRef], add: bool) -> bool {
        let mut updated = false;
        if add {
            let local_paths: HashSet<String> = self.charts.iter().map(|it| it.path.clone()).collect();
            for chart in charts {
                if !local_paths.contains(&chart.path) {
                    self.charts.push(chart.clone());
                    updated = true;
                }
            }
        } else {
            let to_remove: HashSet<ChartRef> = charts.iter().cloned().collect();
            self.charts.retain(|it| {
                if to_remove.contains(it) {
                    updated = true;
                    false
                } else {
                    true
                }
            });
        }
        if !updated {
            return false;
        }
        let _ = get_data().set_collection_info(&uuid, self);
        true
    }
}
