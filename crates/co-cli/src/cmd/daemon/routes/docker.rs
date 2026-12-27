//! The machine that Docker runs in.

use std::sync::Arc;

use co_messages::answer::Served;

use super::Handlers;
use crate::cmd::daemon::common::Common;

impl Common<'_> {
    /// The handlers of the holds of Docker's machine; none where no settings describe one.
    pub fn docker_holds(&self) -> Handlers {
        let Some(docker) = &self.docker else {
            return Vec::new()
        };
        let identify = &self.identify;
        vec![
            Arc::new(Served::<co_docker::HoldRoute, _>::of(
                docker.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<co_docker::ExtendRoute, _>::of(
                docker.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<co_docker::DoneRoute, _>::of(
                docker.clone(),
                identify.clone(),
            )),
            Arc::new(Served::<co_docker::LookRoute, _>::of(
                docker.clone(),
                identify.clone(),
            )),
        ]
    }
}
