//! `spec.activeDeadlineSeconds` on the job CRs reaches the batch/v1 Job.
//!
//! Acceptance criteria, for restore, backup, init and upgrade:
//! - unset, the Job gets the operator's default for that kind;
//! - set, the Job gets the requested value;
//! - zero or negative is refused by the API server, since Kubernetes would
//!   stop such a Job at once.
//!
//! OdooStagingRefreshJob's sub-Jobs are covered by the unit tests in
//! `cloning_from_source.rs`.

use k8s_openapi::api::batch::v1::Job;
use kube::api::{Api, PostParams};
use serde_json::{json, Value};

use super::common::*;
use odoo_operator::crd::odoo_backup_job::OdooBackupJob;
use odoo_operator::crd::odoo_init_job::OdooInitJob;
use odoo_operator::crd::odoo_instance::OdooInstancePhase;
use odoo_operator::crd::odoo_restore_job::OdooRestoreJob;
use odoo_operator::crd::odoo_upgrade_job::OdooUpgradeJob;

fn s3() -> Value {
    json!({ "bucket": "b", "objectKey": "k", "endpoint": "http://localhost:9000" })
}

fn restore_spec(instance: &str) -> Value {
    json!({
        "odooInstanceRef": { "name": instance },
        "source": { "type": "s3", "s3": s3() },
    })
}

/// Create a job CR, with `activeDeadlineSeconds` when given.
async fn create<T>(
    ctx: &TestContext,
    name: &str,
    mut spec: Value,
    deadline: Option<i64>,
) -> kube::Result<T>
where
    T: kube::Resource<DynamicType = (), Scope = kube::core::NamespaceResourceScope>
        + Clone
        + std::fmt::Debug
        + serde::de::DeserializeOwned
        + serde::Serialize,
{
    if let Some(d) = deadline {
        spec["activeDeadlineSeconds"] = json!(d);
    }
    let cr: T = serde_json::from_value(json!({
        "apiVersion": T::api_version(&()),
        "kind": T::kind(&()),
        "metadata": { "name": name, "namespace": &ctx.ns },
        "spec": spec,
    }))
    .unwrap();
    Api::<T>::namespaced(ctx.client.clone(), &ctx.ns)
        .create(&PostParams::default(), &cr)
        .await
}

/// The deadline of the batch/v1 Job behind a job CR, and that Job's name.
async fn job_deadline<T>(ctx: &TestContext, cr_name: &str) -> (Option<i64>, String)
where
    T: kube::Resource<DynamicType = (), Scope = kube::core::NamespaceResourceScope>
        + Clone
        + std::fmt::Debug
        + serde::de::DeserializeOwned
        + serde::Serialize,
{
    let name = wait_for_k8s_job_name::<T>(&ctx.client, &ctx.ns, cr_name).await;
    let job = Api::<Job>::namespaced(ctx.client.clone(), &ctx.ns)
        .get(&name)
        .await
        .expect("batch/v1 Job exists");
    (job.spec.unwrap().active_deadline_seconds, name)
}

#[tokio::test]
async fn init_job_deadline() {
    for (instance, requested, expected) in [
        ("test-dl-init-def", None, 3600),
        ("test-dl-init-set", Some(21_600), 21_600),
    ] {
        let ctx = TestContext::new(instance).await;
        assert!(
            wait_for_phase(
                &ctx.client,
                &ctx.ns,
                instance,
                OdooInstancePhase::Uninitialized
            )
            .await
        );
        let spec = json!({ "odooInstanceRef": { "name": instance } });
        create::<OdooInitJob>(&ctx, "dl", spec, requested)
            .await
            .unwrap();
        let (deadline, _) = job_deadline::<OdooInitJob>(&ctx, "dl").await;
        assert_eq!(deadline, Some(expected), "requested {requested:?}");
    }
}

#[tokio::test]
async fn restore_job_deadline() {
    for (instance, requested, expected) in [
        ("test-dl-rest-def", None, 3600),
        ("test-dl-rest-set", Some(21_600), 21_600),
    ] {
        let ctx = TestContext::new(instance).await;
        assert!(
            wait_for_phase(
                &ctx.client,
                &ctx.ns,
                instance,
                OdooInstancePhase::Uninitialized
            )
            .await
        );
        create::<OdooRestoreJob>(&ctx, "dl", restore_spec(instance), requested)
            .await
            .unwrap();
        let (deadline, _) = job_deadline::<OdooRestoreJob>(&ctx, "dl").await;
        assert_eq!(deadline, Some(expected), "requested {requested:?}");
    }
}

#[tokio::test]
async fn backup_and_upgrade_job_deadlines() {
    let instance = "test-dl-run";
    let ctx = TestContext::new(instance).await;
    let (c, ns) = (&ctx.client, ctx.ns.as_str());
    let ready_handle = fast_track_to_running(&ctx, "test-dl-run-init").await;

    for (name, requested, expected) in [("bk-def", None, 5400), ("bk-set", Some(28_800), 28_800)] {
        let spec = json!({ "odooInstanceRef": { "name": instance }, "destination": s3() });
        create::<OdooBackupJob>(&ctx, name, spec, requested)
            .await
            .unwrap();
        let (deadline, job) = job_deadline::<OdooBackupJob>(&ctx, name).await;
        assert_eq!(deadline, Some(expected), "backup, requested {requested:?}");
        fake_job_succeeded(c, ns, &job).await;
        assert!(wait_for_phase(c, ns, instance, OdooInstancePhase::Running).await);
    }

    for (name, requested, expected) in [("up-def", None, 3600), ("up-set", Some(14_400), 14_400)] {
        let spec = json!({ "odooInstanceRef": { "name": instance }, "modules": ["base"] });
        create::<OdooUpgradeJob>(&ctx, name, spec, requested)
            .await
            .unwrap();
        let (deadline, job) = job_deadline::<OdooUpgradeJob>(&ctx, name).await;
        assert_eq!(deadline, Some(expected), "upgrade, requested {requested:?}");
        fake_job_succeeded(c, ns, &job).await;
        assert!(wait_for_phase(c, ns, instance, OdooInstancePhase::Running).await);
    }
    ready_handle.abort();
}

#[tokio::test]
async fn non_positive_deadline_is_refused() {
    let instance = "test-dl-zero";
    let ctx = TestContext::new(instance).await;
    for bad in [0, -1] {
        let err = create::<OdooRestoreJob>(&ctx, "dl", restore_spec(instance), Some(bad))
            .await
            .expect_err("a deadline below 1 must be refused");
        assert!(
            err.to_string().contains("activeDeadlineSeconds"),
            "refused for another reason: {err}"
        );
    }
}
