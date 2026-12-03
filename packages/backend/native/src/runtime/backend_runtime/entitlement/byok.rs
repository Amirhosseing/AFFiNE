use affine_core::access_control::{ByokAccessContext, ByokExecution, Rights, evaluate_byok_access};
use napi::Result;
use sqlx::Row;

use super::{
  BackendRuntime, CoreDeployment, Deployment, RuntimeError, RuntimeResult, has_paid_ai_subscription,
  load_decision_time, resolve_user_entitlement, resolve_workspace_entitlement,
};

#[derive(Debug)]
#[napi_derive::napi(object)]
pub struct RuntimeByokEntitlement {
  pub server: bool,
  pub local: bool,
}

#[napi_derive::napi]
impl BackendRuntime {
  #[napi]
  pub async fn has_ai_entitlement_v1(&self, user_id: String) -> Result<bool> {
    if self.config()?.deployment != Deployment::Cloud {
      return Ok(false);
    }
    Ok(has_paid_ai_subscription(&self.pool().await?, &user_id).await?)
  }

  #[napi]
  pub async fn has_workspace_commercial_entitlement_v1(&self, workspace_id: String) -> Result<bool> {
    let pool = self.pool().await?;
    let mut tx = pool
      .begin()
      .await
      .map_err(|e| RuntimeError::database("begin workspace entitlement read", e))?;
    let now = load_decision_time(&mut tx, "workspace entitlement clock").await?;
    let grant = resolve_workspace_entitlement(&mut tx, self.config()?.deployment, &workspace_id, now).await?;
    tx.commit()
      .await
      .map_err(|e| RuntimeError::database("commit workspace entitlement read", e))?;
    Ok(grant.rights.commercial)
  }

  #[napi]
  pub async fn get_byok_entitlement_v1(
    &self,
    workspace_id: String,
    actor_id: Option<String>,
  ) -> Result<RuntimeByokEntitlement> {
    let deployment = self.config()?.deployment;
    let Some(grants) = load_byok_grants(&self.pool().await?, deployment, &workspace_id, actor_id.as_deref()).await?
    else {
      return Ok(RuntimeByokEntitlement {
        server: false,
        local: false,
      });
    };
    Ok(RuntimeByokEntitlement {
      server: grants.allows(deployment, ByokExecution::Server),
      local: grants.allows(deployment, ByokExecution::Local),
    })
  }
}

/// Workspace, owner and actor rights read from one repeatable-read snapshot.
pub(in crate::runtime::backend_runtime) struct ByokGrants {
  pub(in crate::runtime::backend_runtime) workspace: Rights,
  owner: Rights,
  actor: Option<Rights>,
}

impl ByokGrants {
  pub(in crate::runtime::backend_runtime) fn allows(&self, deployment: Deployment, execution: ByokExecution) -> bool {
    (deployment != Deployment::SelfHosted || self.workspace.copilot_byok)
      && evaluate_byok_access(
        ByokAccessContext {
          deployment: match deployment {
            Deployment::Cloud => CoreDeployment::Cloud,
            Deployment::SelfHosted => CoreDeployment::SelfHosted,
          },
          execution,
        },
        Some(self.workspace),
        Some(self.owner),
        self.actor,
      )
      .allowed
  }
}

/// Returns `None` when the workspace does not exist and `workspace_owner_not_found` when it has no active owner.
pub(in crate::runtime::backend_runtime) async fn load_byok_grants(
  pool: &sqlx::PgPool,
  deployment: Deployment,
  workspace_id: &str,
  actor_id: Option<&str>,
) -> RuntimeResult<Option<ByokGrants>> {
  let mut tx = pool
    .begin()
    .await
    .map_err(|e| RuntimeError::database("begin BYOK entitlement read", e))?;
  sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
    .execute(&mut *tx)
    .await
    .map_err(|e| RuntimeError::database("set BYOK snapshot", e))?;
  let row = sqlx::query(
    "SELECT m.user_id FROM workspaces w LEFT JOIN workspace_members m ON m.workspace_id=w.id AND m.role='owner' AND \
     m.state='active' WHERE w.id=$1",
  )
  .bind(workspace_id)
  .fetch_optional(&mut *tx)
  .await
  .map_err(|e| RuntimeError::database("read BYOK workspace owner", e))?;
  let Some(row) = row else {
    return Ok(None);
  };
  let owner_id: String = row
    .get::<Option<String>, _>("user_id")
    .ok_or_else(|| RuntimeError::invalid_input("workspace_owner_not_found"))?;
  let now = load_decision_time(&mut tx, "BYOK entitlement clock").await?;
  let workspace = resolve_workspace_entitlement(&mut tx, deployment, workspace_id, now)
    .await?
    .rights;
  let owner = resolve_user_entitlement(&mut tx, deployment, &owner_id, workspace_id, now)
    .await?
    .rights;
  let actor = match actor_id {
    Some(actor_id) if actor_id == owner_id => Some(owner),
    Some(actor_id) => Some(
      resolve_user_entitlement(&mut tx, deployment, actor_id, workspace_id, now)
        .await?
        .rights,
    ),
    None => None,
  };
  tx.commit()
    .await
    .map_err(|e| RuntimeError::database("commit BYOK entitlement read", e))?;
  Ok(Some(ByokGrants {
    workspace,
    owner,
    actor,
  }))
}
