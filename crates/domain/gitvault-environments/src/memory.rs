//! The in-memory [`EnvironmentStore`]: one map behind a mutex, ids from
//! counters.

use std::collections::BTreeMap;
use std::future::{ready, Future};
use std::sync::Mutex;

use gitvault_core::StorageError;

use crate::model::{Environment, Rule};
use crate::ports::EnvironmentStore;
use crate::Timestamp;

#[derive(Default)]
struct State {
    /// By environment id.
    environments: BTreeMap<u64, Environment>,
    next_environment: u64,
    next_gate: u64,
    next_policy: u64,
}

impl State {
    fn assign_ids(&mut self, env: &mut Environment) {
        for gate in &mut env.gates {
            if gate.id == 0 {
                self.next_gate += 1;
                gate.id = self.next_gate;
            }
            if let Rule::BranchPolicy { policies, .. } = &mut gate.rule {
                for p in policies.iter_mut().filter(|p| p.id == 0) {
                    self.next_policy += 1;
                    p.id = self.next_policy;
                }
            }
        }
    }
}

/// Environments in memory. Names match case-insensitively, as the MySQL
/// collation does.
#[derive(Default)]
pub struct MemEnvironments {
    state: Mutex<State>,
}

impl MemEnvironments {
    /// The lookup key of a name.
    fn fold(name: &str) -> String {
        name.to_lowercase()
    }

    /// Every environment, for tests and seeds.
    ///
    /// # Returns
    /// All environments in id order.
    pub fn all(&self) -> Vec<Environment> {
        self.state.lock().unwrap().environments.values().cloned().collect()
    }
}

impl EnvironmentStore for MemEnvironments {
    fn list(&self, repository_id: u64) -> impl Future<Output = Result<Vec<Environment>, StorageError>> + Send + '_ {
        let s = self.state.lock().unwrap();
        ready(Ok(s.environments.values().filter(|e| e.repository_id == repository_id).cloned().collect()))
    }

    fn find(&self, repository_id: u64, name: String) -> impl Future<Output = Result<Option<Environment>, StorageError>> + Send + '_ {
        let key = Self::fold(&name);
        let s = self.state.lock().unwrap();
        ready(Ok(s.environments.values().find(|e| e.repository_id == repository_id && Self::fold(&e.name) == key).cloned()))
    }

    fn create(&self, repository_id: u64, name: String, now: Timestamp)
        -> impl Future<Output = Result<(Environment, bool), StorageError>> + Send + '_ {
        let key = Self::fold(&name);
        let mut s = self.state.lock().unwrap();
        if let Some(e) = s.environments.values().find(|e| e.repository_id == repository_id && Self::fold(&e.name) == key) {
            return ready(Ok((e.clone(), false)));
        }
        s.next_environment += 1;
        let env = Environment::new(s.next_environment, repository_id, name, now);
        s.environments.insert(env.id, env.clone());
        ready(Ok((env, true)))
    }

    fn save(&self, mut environment: Environment) -> impl Future<Output = Result<Environment, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        if !s.environments.get(&environment.id).is_some_and(|e| e.repository_id == environment.repository_id) {
            return ready(Err(StorageError::Conflict { table: "environments" }));
        }
        s.assign_ids(&mut environment);
        s.environments.insert(environment.id, environment.clone());
        ready(Ok(environment))
    }

    fn delete(&self, repository_id: u64, environment_id: u64) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        let mut s = self.state.lock().unwrap();
        let hit = s.environments.get(&environment_id).is_some_and(|e| e.repository_id == repository_id);
        if hit {
            s.environments.remove(&environment_id);
        }
        ready(Ok(hit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Gate;

    #[tokio::test]
    async fn names_are_unique_per_repository_ignoring_case() {
        let m = MemEnvironments::default();
        let (a, created) = m.create(1, "Production".into(), 10).await.unwrap();
        assert!(created);
        let (b, created) = m.create(1, "production".into(), 20).await.unwrap();
        assert!(!created);
        assert_eq!((a.id, b.name.as_str()), (b.id, "Production"));
        assert!(m.find(1, "PRODUCTION".into()).await.unwrap().is_some());
        assert!(m.find(2, "production".into()).await.unwrap().is_none());
        let (c, _) = m.create(2, "production".into(), 30).await.unwrap();
        assert_ne!(c.id, a.id);
        assert_eq!(m.list(1).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn save_assigns_ids_in_order() {
        let m = MemEnvironments::default();
        let (mut e, _) = m.create(1, "prod".into(), 0).await.unwrap();
        e.gates.push(Gate { id: 0, rule: Rule::WaitTimer { minutes: 1 } });
        e.gates.push(Gate { id: 0, rule: Rule::Custom { integration_id: 4 } });
        let e = m.save(e).await.unwrap();
        assert_eq!(e.gates.iter().map(|g| g.id).collect::<Vec<_>>(), vec![1, 2]);
        assert!(!m.delete(2, e.id).await.unwrap());
        assert!(m.delete(1, e.id).await.unwrap());
        assert!(m.save(e).await.is_err());
    }
}
