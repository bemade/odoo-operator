use kube::CustomResource;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::shared::{OdooInstanceRef, Phase, WebhookConfig};

/// OdooInitJob runs a one-shot database initialisation job against an OdooInstance.
#[derive(CustomResource, Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[kube(
    group = "bemade.org",
    version = "v1alpha1",
    kind = "OdooInitJob",
    shortname = "initjob",
    namespaced,
    status = "OdooInitJobStatus",
    selectable = ".spec.odooInstanceRef.name",
    selectable = ".status.phase",
    printcolumn = r#"{"name": "Target", "type": "string", "jsonPath": ".spec.odooInstanceRef.name"}"#,
    printcolumn = r#"{"name": "Phase", "type": "string", "jsonPath": ".status.phase"}"#,
    printcolumn = r#"{"name": "Age", "type": "date", "jsonPath": ".metadata.creationTimestamp"}"#
)]
#[serde(rename_all = "camelCase")]
pub struct OdooInitJobSpec {
    pub odoo_instance_ref: OdooInstanceRef,

    #[serde(default = "default_modules")]
    pub modules: Vec<String>,

    /// Install demo data during database initialization.
    #[serde(default)]
    pub demo: bool,

    /// Seconds the Kubernetes Job may run before it is stopped and the
    /// initialization marked failed.  Defaults to 3600 (1 hour).  Raise it when many
    /// modules are installed at once.
    /// Read when the Job is created: changing it later does not affect a Job
    /// that is already running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub active_deadline_seconds: Option<i64>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub webhook: Option<WebhookConfig>,
}

fn default_modules() -> Vec<String> {
    vec!["base".to_string()]
}

/// OdooInitJobStatus defines the observed state of OdooInitJob.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OdooInitJobStatus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<Phase>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_name: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_time: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion_time: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditions: Vec<k8s_openapi::apimachinery::pkg::apis::meta::v1::Condition>,
}
