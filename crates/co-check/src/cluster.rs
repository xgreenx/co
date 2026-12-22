//! A namespace of a Kubernetes cluster, read with `kubectl get`.

use std::collections::BTreeSet;

use co_core::CommandRunner;
use jiff::Timestamp;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::json::Json;
use crate::report::Unread;

/// A namespace of the cluster a kubectl context names.
pub(crate) struct Namespace<'a> {
    /// What runs `kubectl`.
    pub(crate) runner: &'a dyn CommandRunner,
    /// The kubectl context.
    pub(crate) context: &'a str,
    /// Its name.
    pub(crate) name: &'a str,
}

impl Namespace<'_> {
    fn get<T: DeserializeOwned>(&self, kind: &str) -> Result<Vec<T>, Unread> {
        let argv = [
            "kubectl",
            "--context",
            self.context,
            "-n",
            self.name,
            "get",
            kind,
            "-o",
            "json",
        ];
        Ok(self.runner.json::<List<T>>(&argv)?.items)
    }

    /// The digest of the one image the pods of `deployment`'s newest ReplicaSet run.
    pub(crate) fn served(&self, deployment: &str) -> Result<String, Unread> {
        let newest = self
            .get::<ReplicaSet>("replicasets")?
            .into_iter()
            .filter(|set| set.metadata.owned_by("Deployment", deployment))
            .max_by_key(|set| set.metadata.creation_timestamp);
        let pods: Vec<Pod> = match newest {
            Some(set) => self
                .get::<Pod>("pods")?
                .into_iter()
                .filter(|pod| pod.metadata.owned_by("ReplicaSet", &set.metadata.name))
                .collect(),
            None => Vec::new(),
        };
        if pods.is_empty() {
            return Err(Unread::new(format!("{deployment} has no pod")));
        }
        let digests: BTreeSet<&str> = pods.iter().flat_map(Pod::digests).collect();
        match Vec::from_iter(digests)[..] {
            [digest] => Ok(digest.to_owned()),
            ref several => Err(Unread::new(format!("the pods run {} images", several.len()))),
        }
    }
}

/// What `kubectl get <kind> -o json` prints.
#[derive(Deserialize)]
struct List<T> {
    items: Vec<T>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    name: String,
    creation_timestamp: Timestamp,
    #[serde(default)]
    owner_references: Vec<Owner>,
}

impl Metadata {
    fn owned_by(&self, kind: &str, name: &str) -> bool {
        self.owner_references.iter().any(|o| o.kind == kind && o.name == name)
    }
}

#[derive(Deserialize)]
struct Owner {
    kind: String,
    name: String,
}

#[derive(Deserialize)]
struct ReplicaSet {
    metadata: Metadata,
}

#[derive(Deserialize)]
struct Pod {
    metadata: Metadata,
    status: PodStatus,
}

impl Pod {
    /// The image digest of each container.
    fn digests(&self) -> impl Iterator<Item = &str> {
        self.status
            .container_statuses
            .iter()
            .map(|c| c.image_id.rsplit_once('@').map_or("", |(_, digest)| digest))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PodStatus {
    #[serde(default)]
    container_statuses: Vec<ContainerStatus>,
}

#[derive(Deserialize)]
struct ContainerStatus {
    /// The image's name and digest, `<name>@sha256:…`.
    #[serde(rename = "imageID")]
    image_id: String,
}
