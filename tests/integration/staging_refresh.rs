use k8s_openapi::api::batch::v1::Job;
use k8s_openapi::api::core::v1::{Container, PersistentVolumeClaim};
use k8s_openapi::api::storage::v1::StorageClass;
use kube::api::{Api, DeleteParams, ListParams, Patch, PatchParams, PostParams};
use serde_json::json;
use std::time::{Duration, Instant};

use super::common::*;
use odoo_operator::crd::odoo_instance::{OdooInstance, OdooInstancePhase};
use odoo_operator::crd::odoo_staging_refresh_job::OdooStagingRefreshJob;
use odoo_operator::crd::shared::Phase;

const TIMEOUT: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(200);

/// Wait for a specific status field on an OdooStagingRefreshJob CR to be
/// set to a non-empty string, then return its value.  The staging refresh
/// has three sub-Jobs (dbJobName, filestoreJobName, neutralizeJobName) so
/// the generic wait_for_k8s_job_name helper (looks at `jobName`) isn't
/// directly usable.
async fn wait_for_refresh_sub_job(
    client: &kube::Client,
    ns: &str,
    crd_name: &str,
    field: &str,
) -> String {
    let api: Api<OdooStagingRefreshJob> = Api::namespaced(client.clone(), ns);
    let start = Instant::now();
    loop {
        if let Ok(obj) = api.get(crd_name).await {
            let v = serde_json::to_value(&obj).unwrap();
            if let Some(name) = v
                .pointer(&format!("/status/{field}"))
                .and_then(|x| x.as_str())
            {
                if !name.is_empty() {
                    return name.to_string();
                }
            }
        }
        assert!(
            start.elapsed() < TIMEOUT,
            "refresh CR {crd_name} never populated status.{field}"
        );
        tokio::time::sleep(POLL).await;
    }
}

/// Happy-path staging refresh: source runs, target gets cloned, neutralize
/// succeeds, target lands in Starting with dbInitialized=true.  Exercises
/// the CloningFromSource phase, the three sub-Job orchestration, and the
/// CompleteRefreshJob transition action.
#[tokio::test]
async fn staging_refresh_happy_path() -> anyhow::Result<()> {
    // Bring source up to Running.  TestContext creates a namespace + a
    // source OdooInstance called "source-inst".
    let ctx = TestContext::new("source-inst").await;
    let (c, ns) = (&ctx.client, ctx.ns.as_str());
    let source_ready = fast_track_to_running(&ctx, "source-init").await;

    // Target OdooInstance: same namespace (v1 constraint), init disabled.
    let target: OdooInstance = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooInstance",
        "metadata": { "name": "target-inst", "namespace": ns },
        "spec": {
            "replicas": 1,
            "cron": { "replicas": 1 },
            "adminPassword": "admin",
            "image": "odoo:18.0",
            "ingress": {
                "hosts": ["target.example.com"],
                "issuer": "letsencrypt",
                "class": "nginx",
            },
            "filestore": { "storageSize": "1Gi", "storageClass": "standard" },
            "init": { "enabled": false },
        }
    }))
    .unwrap();
    let instances: Api<OdooInstance> = Api::namespaced(c.clone(), ns);
    instances.create(&PostParams::default(), &target).await?;
    assert!(
        wait_for_phase(c, ns, "target-inst", OdooInstancePhase::Uninitialized).await,
        "expected target Uninitialized"
    );

    // Create the refresh CR — this drives target into CloningFromSource.
    let refreshes: Api<OdooStagingRefreshJob> = Api::namespaced(c.clone(), ns);
    let refresh: OdooStagingRefreshJob = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooStagingRefreshJob",
        "metadata": { "name": "target-refresh", "namespace": ns },
        "spec": {
            "odooInstanceRef": { "name": "target-inst" },
            "source": { "instanceName": "source-inst" },
            "filestoreMethod": "copy",
        }
    }))
    .unwrap();
    refreshes.create(&PostParams::default(), &refresh).await?;

    assert!(
        wait_for_phase(c, ns, "target-inst", OdooInstancePhase::CloningFromSource).await,
        "expected CloningFromSource after refresh job created"
    );

    // The DB clone Job comes first.  The filestore copy verifies against the
    // clone's ir_attachment, so it waits for the DB clone to succeed.
    let db_job = wait_for_refresh_sub_job(c, ns, "target-refresh", "dbJobName").await;
    for _ in 0..3 {
        touch_instance(c, ns, "target-inst").await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(
            refreshes
                .get("target-refresh")
                .await?
                .status
                .and_then(|s| s.filestore_job_name)
                .is_none(),
            "filestore copy Job launched while the DB clone was still loading"
        );
    }
    let jobs: Api<Job> = Api::namespaced(c.clone(), ns);
    let succeed = |job_name: String| {
        let jobs = jobs.clone();
        async move {
            let patch = json!({ "status": { "succeeded": 1 } });
            jobs.patch_status(
                &job_name,
                &PatchParams::apply("odoo-operator-test"),
                &Patch::Merge(&patch),
            )
            .await
            .expect("patch job status");
        }
    };
    succeed(db_job).await;
    let fs_job = wait_for_refresh_sub_job(c, ns, "target-refresh", "filestoreJobName").await;

    // Copy path: filestore_phase should be Running before the Job succeeds
    // (set when the Job was created), and walk to Completed once the Job's
    // terminal phase is recorded and the settle block mirrors it forward.
    wait_for_filestore_phase(c, ns, "target-refresh", Phase::Running).await;
    succeed(fs_job).await;
    wait_for_filestore_phase(c, ns, "target-refresh", Phase::Completed).await;

    // Neutralize Job spawns after both succeed.
    let neut_job = wait_for_refresh_sub_job(c, ns, "target-refresh", "neutralizeJobName").await;

    // Issue #199: the clone stays in the temp DB; the final Job neutralizes
    // the temp DB (init container) and only then cuts it over (main
    // container), so the live name only ever holds a neutralized database.
    let target_db = odoo_operator::helpers::db_name(&instances.get("target-inst").await?);
    let st = refreshes.get("target-refresh").await?.status.unwrap();
    let temp_db = st.temp_db_name.clone().expect("tempDbName recorded");
    assert_eq!(st.deferred_cutover, Some(true));
    assert_ne!(temp_db, target_db);
    let (inits, mains) = job_containers(c, ns, &neut_job).await;
    assert_eq!(
        inits.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["neutralize"],
        "neutralize must run as the init container, before the cutover"
    );
    assert_eq!(env_value(&inits[0], "DB_NAME"), Some(temp_db.clone()));
    assert_eq!(mains.len(), 1);
    assert_eq!(mains[0].name, "cutover");
    assert_eq!(env_value(&mains[0], "TEMP_DB"), Some(temp_db));
    assert_eq!(env_value(&mains[0], "TGT_DB"), Some(target_db.clone()));
    assert_eq!(
        env_value(&mains[0], "REQUIRE_NEUTRALIZED").as_deref(),
        Some("true")
    );
    // Leftover temp DBs of earlier refreshes are swept before the load.
    assert!(mock_pg().refresh_temp_sweeps(&target_db) >= 1);

    succeed(neut_job).await;

    // Transition: CloningFromSource → Starting, dbInitialized=true.
    assert!(
        wait_for_phase(c, ns, "target-inst", OdooInstancePhase::Starting).await,
        "expected Starting after all refresh sub-jobs succeeded"
    );
    let target_after = instances.get("target-inst").await?;
    assert!(
        target_after
            .status
            .map(|s| s.db_initialized)
            .unwrap_or(false),
        "dbInitialized must be true after successful refresh"
    );

    source_ready.abort();
    Ok(())
}

/// Refresh onto an emptyDir target without `skipFilestore`: no filestore Job
/// is created, the skip is recorded as `filestorePhase: Completed`, and the
/// refresh finishes once the DB and neutralize Jobs succeed.
#[tokio::test]
async fn staging_refresh_onto_empty_dir_target_completes() -> anyhow::Result<()> {
    let ctx = TestContext::new("src-ephem").await;
    let (c, ns) = (&ctx.client, ctx.ns.as_str());
    let source_ready = fast_track_to_running(&ctx, "src-ephem-init").await;

    let target: OdooInstance = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooInstance",
        "metadata": { "name": "tgt-ephem", "namespace": ns },
        "spec": {
            "replicas": 1,
            "cron": { "replicas": 1 },
            "adminPassword": "admin",
            "image": "odoo:18.0",
            "ingress": {
                "hosts": ["tgt-ephem.example.com"],
                "issuer": "letsencrypt",
                "class": "nginx",
            },
            "filestore": { "emptyDir": true },
            "init": { "enabled": false },
        }
    }))
    .unwrap();
    let instances: Api<OdooInstance> = Api::namespaced(c.clone(), ns);
    instances.create(&PostParams::default(), &target).await?;
    assert!(
        wait_for_phase(c, ns, "tgt-ephem", OdooInstancePhase::Uninitialized).await,
        "expected target Uninitialized"
    );

    let refreshes: Api<OdooStagingRefreshJob> = Api::namespaced(c.clone(), ns);
    let refresh: OdooStagingRefreshJob = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooStagingRefreshJob",
        "metadata": { "name": "tgt-ephem-refresh", "namespace": ns },
        "spec": {
            "odooInstanceRef": { "name": "tgt-ephem" },
            "source": { "instanceName": "src-ephem" },
            "filestoreMethod": "copy",
        }
    }))
    .unwrap();
    refreshes.create(&PostParams::default(), &refresh).await?;

    assert!(
        wait_for_phase(c, ns, "tgt-ephem", OdooInstancePhase::CloningFromSource).await,
        "expected CloningFromSource after refresh job created"
    );

    // The skipped filestore step is recorded without a Job.
    wait_for_filestore_phase(c, ns, "tgt-ephem-refresh", Phase::Completed).await;
    let jobs: Api<Job> = Api::namespaced(c.clone(), ns);
    let succeed = |job_name: String| {
        let jobs = jobs.clone();
        async move {
            let patch = json!({ "status": { "succeeded": 1 } });
            jobs.patch_status(
                &job_name,
                &PatchParams::apply("odoo-operator-test"),
                &Patch::Merge(&patch),
            )
            .await
            .expect("patch job status");
        }
    };
    let db_job = wait_for_refresh_sub_job(c, ns, "tgt-ephem-refresh", "dbJobName").await;
    succeed(db_job).await;

    let neut_job = wait_for_refresh_sub_job(c, ns, "tgt-ephem-refresh", "neutralizeJobName").await;
    succeed(neut_job).await;

    assert!(
        wait_for_phase(c, ns, "tgt-ephem", OdooInstancePhase::Starting).await,
        "expected Starting after DB and neutralize succeeded on an emptyDir target"
    );
    let after = refreshes.get("tgt-ephem-refresh").await?;
    assert!(
        after
            .status
            .as_ref()
            .and_then(|s| s.filestore_job_name.as_deref())
            .is_none(),
        "no filestore Job should be created for an emptyDir target"
    );
    assert_filestore_skip_recorded(c, ns, "tgt-ephem-refresh", "TargetEmptyDir").await;

    source_ready.abort();
    Ok(())
}

/// Wait until the refresh CR says WHY its filestore step was skipped: a
/// `FilestoreSkipped` condition with `reason`, the same reason in
/// `status.message`, and a `FilestoreSkipped` Event on the CR.  Without these
/// a skipped step reads exactly like a filestore copy that ran and finished.
async fn assert_filestore_skip_recorded(
    client: &kube::Client,
    ns: &str,
    crd_name: &str,
    reason: &str,
) {
    use k8s_openapi::api::events::v1::Event;
    let refreshes: Api<OdooStagingRefreshJob> = Api::namespaced(client.clone(), ns);
    let events: Api<Event> = Api::namespaced(client.clone(), ns);
    let start = Instant::now();
    loop {
        let status = refreshes
            .get(crd_name)
            .await
            .ok()
            .and_then(|r| r.status)
            .unwrap_or_default();
        let condition = status
            .conditions
            .iter()
            .any(|c| c.type_ == "FilestoreSkipped" && c.status == "True" && c.reason == reason);
        let message = status
            .message
            .as_deref()
            .is_some_and(|m| m.starts_with("filestore skipped:"));
        let event = events
            .list(&ListParams::default())
            .await
            .map(|l| {
                l.items.iter().any(|e| {
                    e.reason.as_deref() == Some("FilestoreSkipped")
                        && e.regarding.as_ref().and_then(|r| r.name.as_deref()) == Some(crd_name)
                })
            })
            .unwrap_or(false);
        if condition && message && event {
            return;
        }
        assert!(
            start.elapsed() < TIMEOUT,
            "refresh {crd_name} never recorded its filestore skip (reason {reason}): \
             condition={condition} message={message} event={event}; status={status:?}"
        );
        tokio::time::sleep(POLL).await;
    }
}

/// Refresh FROM an emptyDir source (e.g. a production instance whose
/// attachments live in object storage) onto a PVC-backed target: there is no
/// source PVC to snapshot or copy, so no filestore Job runs, the skip is
/// recorded as `filestorePhase: Completed` with its reason, and the refresh
/// finishes on the DB and neutralize Jobs alone.  The source and target
/// emptyDir cases share one condition today; this keeps the source side from
/// silently breaking if they are ever split (#204).
#[tokio::test]
async fn staging_refresh_from_empty_dir_source_completes() -> anyhow::Result<()> {
    let ctx = TestContext::new_ns().await;
    let (c, ns) = (&ctx.client, ctx.ns.as_str());
    let instances: Api<OdooInstance> = Api::namespaced(c.clone(), ns);
    let source: OdooInstance = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooInstance",
        "metadata": { "name": "src-ephem-src", "namespace": ns },
        "spec": {
            "replicas": 1,
            "cron": { "replicas": 1 },
            "adminPassword": "admin",
            "image": "odoo:18.0",
            "ingress": {
                "hosts": ["src-ephem-src.example.com"],
                "issuer": "letsencrypt",
                "class": "nginx",
            },
            "filestore": { "emptyDir": true },
            "init": { "enabled": false },
        }
    }))
    .unwrap();
    instances.create(&PostParams::default(), &source).await?;
    let source_ready = fast_track_to_running(&ctx, "src-ephem-src-init").await;

    let target: OdooInstance = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooInstance",
        "metadata": { "name": "tgt-pvc", "namespace": ns },
        "spec": {
            "replicas": 1,
            "cron": { "replicas": 1 },
            "adminPassword": "admin",
            "image": "odoo:18.0",
            "ingress": {
                "hosts": ["tgt-pvc.example.com"],
                "issuer": "letsencrypt",
                "class": "nginx",
            },
            "filestore": { "storageSize": "1Gi", "storageClass": "standard" },
            "init": { "enabled": false },
        }
    }))
    .unwrap();
    instances.create(&PostParams::default(), &target).await?;
    assert!(
        wait_for_phase(c, ns, "tgt-pvc", OdooInstancePhase::Uninitialized).await,
        "expected target Uninitialized"
    );

    // `auto`, the default: the method a real refresh would use.  With a
    // PVC-backed source it would pick snapshot or copy; here neither applies.
    let refreshes: Api<OdooStagingRefreshJob> = Api::namespaced(c.clone(), ns);
    let refresh: OdooStagingRefreshJob = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooStagingRefreshJob",
        "metadata": { "name": "tgt-pvc-refresh", "namespace": ns },
        "spec": {
            "odooInstanceRef": { "name": "tgt-pvc" },
            "source": { "instanceName": "src-ephem-src" },
        }
    }))
    .unwrap();
    refreshes.create(&PostParams::default(), &refresh).await?;

    assert!(
        wait_for_phase(c, ns, "tgt-pvc", OdooInstancePhase::CloningFromSource).await,
        "expected CloningFromSource after refresh job created"
    );
    wait_for_filestore_phase(c, ns, "tgt-pvc-refresh", Phase::Completed).await;
    assert_filestore_skip_recorded(c, ns, "tgt-pvc-refresh", "SourceEmptyDir").await;

    let jobs: Api<Job> = Api::namespaced(c.clone(), ns);
    let db_job = wait_for_refresh_sub_job(c, ns, "tgt-pvc-refresh", "dbJobName").await;
    fake_job_succeeded(c, ns, &db_job).await;
    let neut_job = wait_for_refresh_sub_job(c, ns, "tgt-pvc-refresh", "neutralizeJobName").await;
    fake_job_succeeded(c, ns, &neut_job).await;

    assert!(
        wait_for_phase(c, ns, "tgt-pvc", OdooInstancePhase::Starting).await,
        "expected Starting after DB and neutralize succeeded from an emptyDir source"
    );
    let after = refreshes.get("tgt-pvc-refresh").await?;
    let status = after.status.unwrap_or_default();
    assert!(
        status.filestore_job_name.is_none(),
        "no filestore Job should be created for an emptyDir source"
    );
    assert!(
        status.source_snapshot.is_none(),
        "an emptyDir source has no PVC to snapshot"
    );
    // Nothing the refresh created touches a filestore: only the DB clone
    // and neutralize Jobs exist.
    let created: Vec<String> = jobs
        .list(&ListParams::default())
        .await?
        .items
        .into_iter()
        .filter_map(|j| j.metadata.name)
        .filter(|n| n.starts_with("tgt-pvc-refresh-"))
        .collect();
    assert!(
        created
            .iter()
            .all(|n| n.starts_with("tgt-pvc-refresh-db-") || n.starts_with("tgt-pvc-refresh-neut-")),
        "unexpected refresh Jobs for an emptyDir source: {created:?}"
    );

    source_ready.abort();
    Ok(())
}

/// `skipFilestore: true` records its skip the same way as an emptyDir skip
/// (#203): `filestorePhase: Completed`, a reason, and an Event.
#[tokio::test]
async fn staging_refresh_skip_filestore_records_the_skip() -> anyhow::Result<()> {
    let ctx = TestContext::new("src-skip").await;
    let (c, ns) = (&ctx.client, ctx.ns.as_str());
    let source_ready = fast_track_to_running(&ctx, "src-skip-init").await;

    let target: OdooInstance = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooInstance",
        "metadata": { "name": "tgt-skip", "namespace": ns },
        "spec": {
            "replicas": 1,
            "cron": { "replicas": 1 },
            "adminPassword": "admin",
            "image": "odoo:18.0",
            "ingress": {
                "hosts": ["tgt-skip.example.com"],
                "issuer": "letsencrypt",
                "class": "nginx",
            },
            "filestore": { "storageSize": "1Gi", "storageClass": "standard" },
            "init": { "enabled": false },
        }
    }))
    .unwrap();
    let instances: Api<OdooInstance> = Api::namespaced(c.clone(), ns);
    instances.create(&PostParams::default(), &target).await?;
    assert!(
        wait_for_phase(c, ns, "tgt-skip", OdooInstancePhase::Uninitialized).await,
        "expected target Uninitialized"
    );

    let refreshes: Api<OdooStagingRefreshJob> = Api::namespaced(c.clone(), ns);
    let refresh: OdooStagingRefreshJob = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooStagingRefreshJob",
        "metadata": { "name": "tgt-skip-refresh", "namespace": ns },
        "spec": {
            "odooInstanceRef": { "name": "tgt-skip" },
            "source": { "instanceName": "src-skip" },
            "skipFilestore": true,
        }
    }))
    .unwrap();
    refreshes.create(&PostParams::default(), &refresh).await?;

    wait_for_filestore_phase(c, ns, "tgt-skip-refresh", Phase::Completed).await;
    assert_filestore_skip_recorded(c, ns, "tgt-skip-refresh", "SkipFilestore").await;

    source_ready.abort();
    Ok(())
}

/// Failure path: DB clone Job fails → refresh aggregate Failed → target
/// transitions to InitFailed.  Kept deliberately simple (doesn't test
/// filestore-only or neutralize-only failures — the aggregate logic treats
/// any sub-job Failed the same).
#[tokio::test]
async fn staging_refresh_db_failure_goes_to_init_failed() -> anyhow::Result<()> {
    let ctx = TestContext::new("src-fail").await;
    let (c, ns) = (&ctx.client, ctx.ns.as_str());
    let source_ready = fast_track_to_running(&ctx, "src-fail-init").await;

    let target: OdooInstance = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooInstance",
        "metadata": { "name": "tgt-fail", "namespace": ns },
        "spec": {
            "replicas": 1,
            "cron": { "replicas": 1 },
            "adminPassword": "admin",
            "image": "odoo:18.0",
            "ingress": {
                "hosts": ["tgt-fail.example.com"],
                "issuer": "letsencrypt",
                "class": "nginx",
            },
            "filestore": { "storageSize": "1Gi", "storageClass": "standard" },
            "init": { "enabled": false },
        }
    }))
    .unwrap();
    let instances: Api<OdooInstance> = Api::namespaced(c.clone(), ns);
    instances.create(&PostParams::default(), &target).await?;

    let refreshes: Api<OdooStagingRefreshJob> = Api::namespaced(c.clone(), ns);
    let refresh: OdooStagingRefreshJob = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooStagingRefreshJob",
        "metadata": { "name": "tgt-fail-refresh", "namespace": ns },
        "spec": {
            "odooInstanceRef": { "name": "tgt-fail" },
            "source": { "instanceName": "src-fail" },
            "filestoreMethod": "copy",
        }
    }))
    .unwrap();
    refreshes.create(&PostParams::default(), &refresh).await?;

    assert!(
        wait_for_phase(c, ns, "tgt-fail", OdooInstancePhase::CloningFromSource).await,
        "expected CloningFromSource"
    );

    let db_job = wait_for_refresh_sub_job(c, ns, "tgt-fail-refresh", "dbJobName").await;

    // A failed pod alone is a retry, not a failed refresh: the sub-Job's
    // backoffLimit is still running (the snapshot-path rename Job fails pods
    // on purpose until the JuiceFS clone lands).
    let jobs: Api<Job> = Api::namespaced(c.clone(), ns);
    jobs.patch_status(
        &db_job,
        &PatchParams::apply("odoo-operator-test"),
        &Patch::Merge(&json!({ "status": { "failed": 1 } })),
    )
    .await?;
    // Job status changes don't wake the controller on their own; force a
    // reconcile so the check below observes the operator's verdict.
    touch_instance(c, ns, "tgt-fail").await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    let phase = instances
        .get("tgt-fail")
        .await?
        .status
        .and_then(|s| s.phase);
    assert_eq!(
        phase,
        Some(OdooInstancePhase::CloningFromSource),
        "a failed pod with backoff remaining must not fail the refresh"
    );

    fake_job_backoff_exhausted(c, ns, &db_job).await;

    assert!(
        wait_for_phase(c, ns, "tgt-fail", OdooInstancePhase::InitFailed).await,
        "expected InitFailed after DB sub-job failed"
    );

    // dbInitialized remains false — the refresh never finished and never
    // called MarkDbInitialized.
    let tgt = instances.get("tgt-fail").await?;
    assert!(
        !tgt.status.map(|s| s.db_initialized).unwrap_or(true),
        "dbInitialized must remain false on failed refresh"
    );

    // Discourage unused-result warnings from ListParams import.
    let _ = ListParams::default();
    source_ready.abort();
    Ok(())
}

/// Regression: a sub-Job that finishes and is then garbage-collected by
/// `ttlSecondsAfterFinished` (or any other deletion path) must not flip
/// the aggregate refresh into Failed while siblings are still running.
///
/// Production incident: durpro-staging refresh hit InitFailed at 30 min
/// because the DB clone (~14 min) + 15 min TTL caused its batch/v1 Job
/// to disappear while the filestore rsync was still in flight.  The
/// snapshot builder saw 404 on the DB Job, returned `Failed`, and the
/// state machine fired CloningFromSource → InitFailed.
///
/// Fix verified here: the operator records each sub-Job's terminal
/// phase on the parent CR (`status.dbJobPhase` etc.) the first time it
/// observes success; subsequent reconciles read that authoritative
/// record instead of re-fetching the (now-deleted) Job.
#[tokio::test]
async fn staging_refresh_survives_subjob_gc() -> anyhow::Result<()> {
    let ctx = TestContext::new("src-gc").await;
    let (c, ns) = (&ctx.client, ctx.ns.as_str());
    let source_ready = fast_track_to_running(&ctx, "src-gc-init").await;

    let target: OdooInstance = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooInstance",
        "metadata": { "name": "tgt-gc", "namespace": ns },
        "spec": {
            "replicas": 1,
            "cron": { "replicas": 1 },
            "adminPassword": "admin",
            "image": "odoo:18.0",
            "ingress": {
                "hosts": ["tgt-gc.example.com"],
                "issuer": "letsencrypt",
                "class": "nginx",
            },
            "filestore": { "storageSize": "1Gi", "storageClass": "standard" },
            "init": { "enabled": false },
        }
    }))
    .unwrap();
    let instances: Api<OdooInstance> = Api::namespaced(c.clone(), ns);
    instances.create(&PostParams::default(), &target).await?;

    let refreshes: Api<OdooStagingRefreshJob> = Api::namespaced(c.clone(), ns);
    let refresh: OdooStagingRefreshJob = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooStagingRefreshJob",
        "metadata": { "name": "tgt-gc-refresh", "namespace": ns },
        "spec": {
            "odooInstanceRef": { "name": "tgt-gc" },
            "source": { "instanceName": "src-gc" },
            "filestoreMethod": "copy",
        }
    }))
    .unwrap();
    refreshes.create(&PostParams::default(), &refresh).await?;
    assert!(
        wait_for_phase(c, ns, "tgt-gc", OdooInstancePhase::CloningFromSource).await,
        "expected CloningFromSource"
    );

    // Step 1: succeed the DB Job; the filestore copy Job follows it.
    let db_job = wait_for_refresh_sub_job(c, ns, "tgt-gc-refresh", "dbJobName").await;
    let jobs: Api<Job> = Api::namespaced(c.clone(), ns);
    jobs.patch_status(
        &db_job,
        &PatchParams::apply("odoo-operator-test"),
        &Patch::Merge(&json!({ "status": { "succeeded": 1 } })),
    )
    .await?;

    // Step 2: wait for the operator to record the DB sub-Job's terminal
    // phase on the parent CR.  This is the canonical record that survives
    // GC of the underlying Job.
    let start = Instant::now();
    loop {
        let r = refreshes.get("tgt-gc-refresh").await?;
        if matches!(
            r.status.as_ref().and_then(|s| s.db_job_phase.as_ref()),
            Some(Phase::Completed)
        ) {
            break;
        }
        assert!(
            start.elapsed() < TIMEOUT,
            "operator never recorded dbJobPhase=Completed"
        );
        tokio::time::sleep(POLL).await;
    }
    let fs_job = wait_for_refresh_sub_job(c, ns, "tgt-gc-refresh", "filestoreJobName").await;

    // Step 3: simulate TTL-based GC by deleting the (succeeded) DB Job.
    jobs.delete(&db_job, &DeleteParams::default()).await?;

    // Step 4: succeed the filestore Job.  The operator must now consult
    // the recorded dbJobPhase rather than re-fetching the deleted DB Job;
    // otherwise the aggregate would roll up to Failed and the target would
    // transition to InitFailed.
    jobs.patch_status(
        &fs_job,
        &PatchParams::apply("odoo-operator-test"),
        &Patch::Merge(&json!({ "status": { "succeeded": 1 } })),
    )
    .await?;

    // Step 5: neutralize Job spawns iff db_done && fs_done held true,
    // proving the recorded phase carried the DB clone's success forward.
    let neut_job = wait_for_refresh_sub_job(c, ns, "tgt-gc-refresh", "neutralizeJobName").await;
    jobs.patch_status(
        &neut_job,
        &PatchParams::apply("odoo-operator-test"),
        &Patch::Merge(&json!({ "status": { "succeeded": 1 } })),
    )
    .await?;

    assert!(
        wait_for_phase(c, ns, "tgt-gc", OdooInstancePhase::Starting).await,
        "expected Starting after refresh succeeded despite DB Job being GC'd"
    );

    source_ready.abort();
    Ok(())
}

/// Init and main containers of a batch/v1 Job's pod template.
async fn job_containers(
    client: &kube::Client,
    ns: &str,
    job_name: &str,
) -> (Vec<Container>, Vec<Container>) {
    let jobs: Api<Job> = Api::namespaced(client.clone(), ns);
    let pod = jobs
        .get(job_name)
        .await
        .unwrap_or_else(|e| panic!("Job {job_name} must exist: {e}"))
        .spec
        .unwrap()
        .template
        .spec
        .unwrap();
    (pod.init_containers.unwrap_or_default(), pod.containers)
}

/// Literal value of a container's env var (`None` if unset or `valueFrom`).
fn env_value(container: &Container, name: &str) -> Option<String> {
    container
        .env
        .as_ref()?
        .iter()
        .find(|e| e.name == name)
        .and_then(|e| e.value.clone())
}

/// Wait until `status.filestorePhase` on the refresh CR matches `expected`.
async fn wait_for_filestore_phase(
    client: &kube::Client,
    ns: &str,
    crd_name: &str,
    expected: Phase,
) {
    let api: Api<OdooStagingRefreshJob> = Api::namespaced(client.clone(), ns);
    let start = Instant::now();
    loop {
        if let Ok(obj) = api.get(crd_name).await {
            if obj.status.as_ref().and_then(|s| s.filestore_phase.as_ref()) == Some(&expected) {
                return;
            }
        }
        assert!(
            start.elapsed() < TIMEOUT,
            "refresh CR {crd_name} never reached filestorePhase={expected:?}"
        );
        tokio::time::sleep(POLL).await;
    }
}

/// Patch a PVC's status to `Bound` so the operator's snapshot-path settle
/// block can observe it.  envtest has no PV controller, so PVCs never bind
/// on their own.  Also strips the `kubernetes.io/pvc-protection` finalizer
/// — envtest's API server adds it automatically but has no pvc-protection-
/// controller to strip it after pods detach, so a test PVC would otherwise
/// linger forever in `Terminating` after `delete()`.
async fn fake_pvc_bound(client: &kube::Client, ns: &str, name: &str) {
    let pvcs: Api<PersistentVolumeClaim> = Api::namespaced(client.clone(), ns);
    let start = Instant::now();
    loop {
        if pvcs.get_opt(name).await.ok().flatten().is_some() {
            break;
        }
        assert!(
            start.elapsed() < TIMEOUT,
            "PVC {name} never appeared so it could be marked Bound"
        );
        tokio::time::sleep(POLL).await;
    }
    let mut current = pvcs.get(name).await.expect("get PVC");
    if current.metadata.finalizers.is_some() {
        current.metadata.finalizers = Some(vec![]);
        pvcs.replace(name, &PostParams::default(), &current)
            .await
            .expect("strip pvc-protection finalizer");
    }
    let patch = json!({ "status": { "phase": "Bound" } });
    pvcs.patch_status(name, &PatchParams::default(), &Patch::Merge(&patch))
        .await
        .expect("patch PVC status");
}

/// Fake a `VolumeSnapshot.status.readyToUse: true` so the snapshot-path
/// `ensure_source_snapshot` proceeds past the Pending gate.  envtest has no
/// external-snapshotter, so without this the operator would loop forever
/// waiting for the CSI driver to ack the snapshot.
async fn fake_volume_snapshot_ready(client: &kube::Client, ns: &str, name: &str) {
    use kube_custom_resources_rs::snapshot_storage_k8s_io::v1::volumesnapshots::VolumeSnapshot;
    let snaps: Api<VolumeSnapshot> = Api::namespaced(client.clone(), ns);
    let start = Instant::now();
    loop {
        if snaps.get_opt(name).await.ok().flatten().is_some() {
            break;
        }
        assert!(
            start.elapsed() < TIMEOUT,
            "VolumeSnapshot {name} never appeared so it could be marked ready"
        );
        tokio::time::sleep(POLL).await;
    }
    let patch = json!({ "status": { "readyToUse": true } });
    snaps
        .patch_status(name, &PatchParams::default(), &Patch::Merge(&patch))
        .await
        .expect("patch VolumeSnapshot status");
}

/// Snapshot path: when source and target share a StorageClass and
/// `filestoreMethod: snapshot` is requested, the operator deletes the staging
/// PVC and recreates it (which would clone from the source VolumeSnapshot in a
/// real cluster).  Once the new PVC is Bound, it launches a filestore *rename*
/// Job — the byte-for-byte snapshot clone lands the filestore under the
/// *source* DB name, so it must be renamed to the target DB name before Odoo
/// can resolve `filestore/<db_name>` (otherwise every ir.attachment 500s).
/// `filestore_phase` settles Completed when the rename Job succeeds, which is
/// the gate that lets neutralize spawn.  Regression for both the "fs_done never
/// trips" stall and the missing-rename attachment-404 bug.
#[tokio::test]
async fn staging_refresh_snapshot_path_completes_via_pvc_bound() -> anyhow::Result<()> {
    let ctx = TestContext::new("src-snap").await;
    let (c, ns) = (&ctx.client, ctx.ns.as_str());
    let source_ready = fast_track_to_running(&ctx, "src-snap-init").await;

    let target: OdooInstance = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooInstance",
        "metadata": { "name": "tgt-snap", "namespace": ns },
        "spec": {
            "replicas": 1,
            "cron": { "replicas": 1 },
            "adminPassword": "admin",
            "image": "odoo:18.0",
            "ingress": {
                "hosts": ["tgt-snap.example.com"],
                "issuer": "letsencrypt",
                "class": "nginx",
            },
            "filestore": { "storageSize": "1Gi", "storageClass": "standard" },
            "init": { "enabled": false },
        }
    }))
    .unwrap();
    let instances: Api<OdooInstance> = Api::namespaced(c.clone(), ns);
    instances.create(&PostParams::default(), &target).await?;
    assert!(
        wait_for_phase(c, ns, "tgt-snap", OdooInstancePhase::Uninitialized).await,
        "expected Uninitialized"
    );
    // Strip pvc-protection on the existing staging PVC so the operator's
    // snapshot-path delete can actually complete in envtest.
    fake_pvc_bound(c, ns, "tgt-snap-filestore-pvc").await;

    let refreshes: Api<OdooStagingRefreshJob> = Api::namespaced(c.clone(), ns);
    let refresh: OdooStagingRefreshJob = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooStagingRefreshJob",
        "metadata": { "name": "tgt-snap-refresh", "namespace": ns },
        "spec": {
            "odooInstanceRef": { "name": "tgt-snap" },
            "source": { "instanceName": "src-snap" },
            "filestoreMethod": "snapshot",
        }
    }))
    .unwrap();
    refreshes.create(&PostParams::default(), &refresh).await?;

    assert!(
        wait_for_phase(c, ns, "tgt-snap", OdooInstancePhase::CloningFromSource).await,
        "expected CloningFromSource"
    );

    // DB Job runs as usual on the snapshot path.
    let db_job = wait_for_refresh_sub_job(c, ns, "tgt-snap-refresh", "dbJobName").await;
    let jobs: Api<Job> = Api::namespaced(c.clone(), ns);
    jobs.patch_status(
        &db_job,
        &PatchParams::apply("odoo-operator-test"),
        &Patch::Merge(&json!({ "status": { "succeeded": 1 } })),
    )
    .await?;

    // Snapshot path: the operator first creates a VolumeSnapshot of the
    // source PVC and gates on `readyToUse: true` before recreating the
    // dest PVC.  envtest has no CSI snapshotter, so the test must mark
    // it ready manually.  The snapshot is named `<refresh-crd>-src` per
    // the operator's convention.
    fake_volume_snapshot_ready(c, ns, "tgt-snap-refresh-src").await;

    // filestorePhase should reach Running once the snapshot kickoff patches
    // status (PVC delete + ensure_filestore_pvc complete).
    wait_for_filestore_phase(c, ns, "tgt-snap-refresh", Phase::Running).await;

    // No filestore Job exists until the recreated PVC is Bound — the rename
    // Job mounts that PVC, so it can't be launched before the volume is ready.
    let after = refreshes.get("tgt-snap-refresh").await?;
    assert!(
        after
            .status
            .as_ref()
            .and_then(|s| s.filestore_job_name.as_deref())
            .is_none(),
        "no filestore rename Job before the recreated PVC is Bound"
    );

    // Fake the recreated staging PVC into Bound; the operator then launches
    // the filestore rename Job (renames filestore/<src_db> → filestore/<tgt_db>
    // so the byte-for-byte snapshot clone lines up with the freshly-cloned DB).
    fake_pvc_bound(c, ns, "tgt-snap-filestore-pvc").await;
    let fs_job = wait_for_refresh_sub_job(c, ns, "tgt-snap-refresh", "filestoreJobName").await;

    // filestorePhase stays Running until the rename Job terminates; faking it
    // Succeeded lets the settle block mirror the phase forward to Completed.
    jobs.patch_status(
        &fs_job,
        &PatchParams::apply("odoo-operator-test"),
        &Patch::Merge(&json!({ "status": { "succeeded": 1 } })),
    )
    .await?;
    wait_for_filestore_phase(c, ns, "tgt-snap-refresh", Phase::Completed).await;

    // Neutralize spawns once both DB and filestore are Completed.
    let neut_job = wait_for_refresh_sub_job(c, ns, "tgt-snap-refresh", "neutralizeJobName").await;
    jobs.patch_status(
        &neut_job,
        &PatchParams::apply("odoo-operator-test"),
        &Patch::Merge(&json!({ "status": { "succeeded": 1 } })),
    )
    .await?;

    assert!(
        wait_for_phase(c, ns, "tgt-snap", OdooInstancePhase::Starting).await,
        "expected Starting after snapshot-path refresh succeeded"
    );

    source_ready.abort();
    Ok(())
}

// Note: snapshot-path delete idempotency (operator's `delete()` returning 404
// when the PVC is already gone) is exercised across multiple reconcile ticks
// of `staging_refresh_snapshot_path_completes_via_pvc_bound` — the operator
// re-enters the snapshot branch on every tick until `filestore_phase` is
// Running, so the second tick already hits the 404 path with no error.
// A standalone test was attempted but is fundamentally racy with the
// operator's own ensure_filestore_pvc reconcile recreating the PVC under
// the test's feet; not worth the flakiness for one swallowed error.

/// Auto mode falls back to Copy when source and target StorageClasses
/// differ — CSI volume cloning requires both PVCs to use the same SC, so
/// snapshot is not viable.  Verifies the fallback creates a filestore Job
/// (Copy path) instead of going through the snapshot branch.
#[tokio::test]
async fn staging_refresh_auto_falls_back_to_copy_on_sc_mismatch() -> anyhow::Result<()> {
    // Use the standard test source (storageClass=standard) so
    // fast_track_to_running works as in the other tests.
    let ctx = TestContext::new("src-mix").await;
    let (c, ns) = (&ctx.client, ctx.ns.as_str());
    let source_ready = fast_track_to_running(&ctx, "src-mix-init").await;
    let instances: Api<OdooInstance> = Api::namespaced(c.clone(), ns);

    // Target with a different storageClass.
    let target: OdooInstance = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooInstance",
        "metadata": { "name": "tgt-mix", "namespace": ns },
        "spec": {
            "replicas": 1,
            "cron": { "replicas": 1 },
            "adminPassword": "admin",
            "image": "odoo:18.0",
            "ingress": {
                "hosts": ["tgt-mix.example.com"],
                "issuer": "letsencrypt",
                "class": "nginx",
            },
            "filestore": { "storageSize": "1Gi", "storageClass": "fast-ssd" },
            "init": { "enabled": false },
        }
    }))
    .unwrap();
    instances.create(&PostParams::default(), &target).await?;

    let refreshes: Api<OdooStagingRefreshJob> = Api::namespaced(c.clone(), ns);
    let refresh: OdooStagingRefreshJob = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooStagingRefreshJob",
        "metadata": { "name": "tgt-mix-refresh", "namespace": ns },
        "spec": {
            "odooInstanceRef": { "name": "tgt-mix" },
            "source": { "instanceName": "src-mix" },
            // omit filestoreMethod → Auto (default)
        }
    }))
    .unwrap();
    refreshes.create(&PostParams::default(), &refresh).await?;

    assert!(
        wait_for_phase(c, ns, "tgt-mix", OdooInstancePhase::CloningFromSource).await,
        "expected CloningFromSource"
    );

    // Auto + SC mismatch ⇒ Copy path ⇒ filestoreJobName is set once the DB
    // clone (which the copy verifies against) has succeeded.
    let db_job = wait_for_refresh_sub_job(c, ns, "tgt-mix-refresh", "dbJobName").await;
    fake_job_succeeded(c, ns, &db_job).await;
    let _fs_job = wait_for_refresh_sub_job(c, ns, "tgt-mix-refresh", "filestoreJobName").await;
    wait_for_filestore_phase(c, ns, "tgt-mix-refresh", Phase::Running).await;

    let _ = ListParams::default();
    source_ready.abort();
    Ok(())
}

/// Race regression: on a real cluster, foreground-deleting a PVC returns
/// before the object actually disappears — pvc-protection and CSI
/// finalizers keep it `Bound` with a `deletionTimestamp` until kubelet
/// finishes unmounting consumer pods.  If the snapshot kickoff patches
/// `filestorePhase: Running` while the OLD PVC still lingers `Bound`, the
/// settle block on the next reconcile will see `phase: Bound`, prematurely
/// flip `filestorePhase: Completed`, and let neutralize race against a
/// PVC that's about to vanish.  Reproduced here by adding a custom
/// finalizer to the staging PVC so it sticks around `Bound` after delete.
#[tokio::test]
async fn staging_refresh_snapshot_does_not_complete_while_old_pvc_terminates() -> anyhow::Result<()>
{
    let ctx = TestContext::new("src-snap3").await;
    let (c, ns) = (&ctx.client, ctx.ns.as_str());
    let source_ready = fast_track_to_running(&ctx, "src-snap3-init").await;

    let target: OdooInstance = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooInstance",
        "metadata": { "name": "tgt-snap3", "namespace": ns },
        "spec": {
            "replicas": 1,
            "cron": { "replicas": 1 },
            "adminPassword": "admin",
            "image": "odoo:18.0",
            "ingress": {
                "hosts": ["tgt-snap3.example.com"],
                "issuer": "letsencrypt",
                "class": "nginx",
            },
            "filestore": { "storageSize": "1Gi", "storageClass": "standard" },
            "init": { "enabled": false },
        }
    }))
    .unwrap();
    let instances: Api<OdooInstance> = Api::namespaced(c.clone(), ns);
    instances.create(&PostParams::default(), &target).await?;
    assert!(
        wait_for_phase(c, ns, "tgt-snap3", OdooInstancePhase::Uninitialized).await,
        "expected Uninitialized"
    );

    // Wait for the operator to provision the staging PVC, then fake it
    // Bound and pin a custom finalizer so a subsequent delete() leaves
    // it lingering with deletionTimestamp set — the exact production
    // condition we're guarding against.
    let pvcs: Api<PersistentVolumeClaim> = Api::namespaced(c.clone(), ns);
    let pvc_name = "tgt-snap3-filestore-pvc";
    let start = Instant::now();
    while pvcs.get_opt(pvc_name).await?.is_none() {
        assert!(
            start.elapsed() < TIMEOUT,
            "staging PVC {pvc_name} never appeared"
        );
        tokio::time::sleep(POLL).await;
    }
    fake_pvc_bound(c, ns, pvc_name).await;
    let finalizer_patch = json!({
        "metadata": { "finalizers": ["odoo-operator-test/hold"] }
    });
    pvcs.patch(
        pvc_name,
        &PatchParams::default(),
        &Patch::Merge(&finalizer_patch),
    )
    .await?;

    let refreshes: Api<OdooStagingRefreshJob> = Api::namespaced(c.clone(), ns);
    let refresh: OdooStagingRefreshJob = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooStagingRefreshJob",
        "metadata": { "name": "tgt-snap3-refresh", "namespace": ns },
        "spec": {
            "odooInstanceRef": { "name": "tgt-snap3" },
            "source": { "instanceName": "src-snap3" },
            "filestoreMethod": "snapshot",
        }
    }))
    .unwrap();
    refreshes.create(&PostParams::default(), &refresh).await?;
    assert!(
        wait_for_phase(c, ns, "tgt-snap3", OdooInstancePhase::CloningFromSource).await,
        "expected CloningFromSource"
    );

    // Succeed the DB Job so the refresh's only outstanding work is the
    // filestore step — keeps the assertion focused.
    let db_job = wait_for_refresh_sub_job(c, ns, "tgt-snap3-refresh", "dbJobName").await;
    let jobs: Api<Job> = Api::namespaced(c.clone(), ns);
    jobs.patch_status(
        &db_job,
        &PatchParams::apply("odoo-operator-test"),
        &Patch::Merge(&json!({ "status": { "succeeded": 1 } })),
    )
    .await?;

    // Snapshot path requires a Ready VolumeSnapshot before the operator
    // proceeds to the PVC delete-and-recreate dance that this test is
    // really exercising.
    fake_volume_snapshot_ready(c, ns, "tgt-snap3-refresh-src").await;

    // Wait for the operator to have actually attempted the PVC delete
    // (deletionTimestamp set) before starting the race assertion window —
    // otherwise we'd be asserting on a PVC that's still Bound and
    // pristine, which trips the test invariant before the operator has
    // had a chance to misbehave.
    let wait_start = Instant::now();
    loop {
        let live = pvcs.get(pvc_name).await?;
        if live.metadata.deletion_timestamp.is_some() {
            break;
        }
        assert!(
            wait_start.elapsed() < TIMEOUT,
            "operator never attempted to delete the staging PVC after snapshot ready"
        );
        tokio::time::sleep(POLL).await;
    }

    // Critical assertion: while the old PVC has deletionTimestamp set
    // and is still phase=Bound, filestorePhase MUST NOT reach Completed.
    // Poll for several reconcile cycles to give the operator chances to
    // misbehave.
    let race_window = Duration::from_secs(5);
    let race_start = Instant::now();
    while race_start.elapsed() < race_window {
        let r = refreshes.get("tgt-snap3-refresh").await?;
        let fs_phase = r
            .status
            .as_ref()
            .and_then(|s| s.filestore_phase.as_ref())
            .cloned();
        assert_ne!(
            fs_phase,
            Some(Phase::Completed),
            "filestorePhase flipped to Completed while old PVC was still terminating \
             (deletionTimestamp set, phase=Bound) — premature completion race"
        );
        // The PVC must still be present with a deletionTimestamp — proves
        // the test setup is exercising the race window we care about.
        let live = pvcs.get(pvc_name).await?;
        assert!(
            live.metadata.deletion_timestamp.is_some()
                || live.status.as_ref().and_then(|s| s.phase.as_deref()) != Some("Bound"),
            "test invariant: PVC should still be Bound+terminating during the race window"
        );
        tokio::time::sleep(POLL).await;
    }

    // Recovery (PVC actually disappears, fresh one binds, filestorePhase
    // → Completed) is covered by `staging_refresh_snapshot_path_completes_
    // via_pvc_bound`.  envtest's finalizer-driven deletion path is flaky
    // enough that simulating it here brings little extra coverage.

    source_ready.abort();
    Ok(())
}

// ── Issue #199: neutralize the temp DB, then cut over ───────────────────────

/// A same-namespace staging target with init disabled.  Waits for it to
/// reach Uninitialized unless a refresh for it already exists (it then moves
/// straight on to CloningFromSource).
async fn create_target(
    c: &kube::Client,
    ns: &str,
    name: &str,
    filestore: serde_json::Value,
) -> OdooInstance {
    let created = create_target_no_wait(c, ns, name, filestore).await;
    assert!(
        wait_for_phase(c, ns, name, OdooInstancePhase::Uninitialized).await,
        "expected {name} Uninitialized"
    );
    created
}

async fn create_target_no_wait(
    c: &kube::Client,
    ns: &str,
    name: &str,
    filestore: serde_json::Value,
) -> OdooInstance {
    let target: OdooInstance = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooInstance",
        "metadata": { "name": name, "namespace": ns },
        "spec": {
            "replicas": 1,
            "cron": { "replicas": 1 },
            "adminPassword": "admin",
            "image": "odoo:18.0",
            "ingress": {
                "hosts": [format!("{name}.example.com")],
                "issuer": "letsencrypt",
                "class": "nginx",
            },
            "filestore": filestore,
            "init": { "enabled": false },
        }
    }))
    .unwrap();
    let instances: Api<OdooInstance> = Api::namespaced(c.clone(), ns);
    instances
        .create(&PostParams::default(), &target)
        .await
        .unwrap()
}

async fn create_refresh(
    c: &kube::Client,
    ns: &str,
    name: &str,
    target: &str,
    source: &str,
    extra_spec: serde_json::Value,
) {
    let mut spec = json!({
        "odooInstanceRef": { "name": target },
        "source": { "instanceName": source },
    });
    spec.as_object_mut()
        .unwrap()
        .extend(extra_spec.as_object().unwrap().clone());
    let refresh: OdooStagingRefreshJob = serde_json::from_value(json!({
        "apiVersion": "bemade.org/v1alpha1",
        "kind": "OdooStagingRefreshJob",
        "metadata": { "name": name, "namespace": ns },
        "spec": spec,
    }))
    .unwrap();
    let refreshes: Api<OdooStagingRefreshJob> = Api::namespaced(c.clone(), ns);
    refreshes
        .create(&PostParams::default(), &refresh)
        .await
        .unwrap();
}

async fn refresh_status(
    c: &kube::Client,
    ns: &str,
    name: &str,
) -> odoo_operator::crd::odoo_staging_refresh_job::OdooStagingRefreshJobStatus {
    let refreshes: Api<OdooStagingRefreshJob> = Api::namespaced(c.clone(), ns);
    refreshes
        .get(name)
        .await
        .unwrap()
        .status
        .unwrap_or_default()
}

/// `spec.neutralize: false` still needs the cutover, exactly once: the final
/// Job is a real Job holding only the cutover container (no neutralize, no
/// neutralization check), and its success completes the refresh.
#[tokio::test]
async fn staging_refresh_without_neutralize_still_cuts_over() -> anyhow::Result<()> {
    let ctx = TestContext::new("src-noneut").await;
    let (c, ns) = (&ctx.client, ctx.ns.as_str());
    let source_ready = fast_track_to_running(&ctx, "src-noneut-init").await;
    let target = create_target(
        c,
        ns,
        "tgt-noneut",
        json!({ "storageSize": "1Gi", "storageClass": "standard" }),
    )
    .await;
    let target_db = odoo_operator::helpers::db_name(&target);
    create_refresh(
        c,
        ns,
        "tgt-noneut-refresh",
        "tgt-noneut",
        "src-noneut",
        json!({ "skipFilestore": true, "neutralize": false }),
    )
    .await;
    assert!(
        wait_for_phase(c, ns, "tgt-noneut", OdooInstancePhase::CloningFromSource).await,
        "expected CloningFromSource"
    );

    let db_job = wait_for_refresh_sub_job(c, ns, "tgt-noneut-refresh", "dbJobName").await;
    fake_job_succeeded(c, ns, &db_job).await;

    let final_job =
        wait_for_refresh_sub_job(c, ns, "tgt-noneut-refresh", "neutralizeJobName").await;
    let temp_db = refresh_status(c, ns, "tgt-noneut-refresh")
        .await
        .temp_db_name
        .expect("tempDbName recorded");
    let (inits, mains) = job_containers(c, ns, &final_job).await;
    assert!(
        inits.is_empty(),
        "neutralize disabled: no neutralize container"
    );
    assert_eq!(mains.len(), 1);
    assert_eq!(mains[0].name, "cutover");
    assert_eq!(env_value(&mains[0], "TEMP_DB"), Some(temp_db));
    assert_eq!(env_value(&mains[0], "TGT_DB"), Some(target_db));
    assert_eq!(env_value(&mains[0], "REQUIRE_NEUTRALIZED"), None);

    fake_job_succeeded(c, ns, &final_job).await;
    assert!(
        wait_for_phase(c, ns, "tgt-noneut", OdooInstancePhase::Starting).await,
        "expected Starting once the cutover Job succeeded"
    );

    source_ready.abort();
    Ok(())
}

/// Snapshot path: the filestore rename Job verifies the filestore against
/// the clone's `ir_attachment`, which lives in the temp DB until the cutover
/// and is complete only once the DB clone Job succeeded.  So the rename Job
/// waits for the DB clone even when its PVC is Bound, and targets the temp
/// DB.
#[tokio::test]
async fn staging_refresh_rename_job_waits_for_db_clone_and_reads_temp_db() -> anyhow::Result<()> {
    let ctx = TestContext::new("src-snapdb").await;
    let (c, ns) = (&ctx.client, ctx.ns.as_str());
    let source_ready = fast_track_to_running(&ctx, "src-snapdb-init").await;
    create_target(
        c,
        ns,
        "tgt-snapdb",
        json!({ "storageSize": "1Gi", "storageClass": "standard" }),
    )
    .await;
    fake_pvc_bound(c, ns, "tgt-snapdb-filestore-pvc").await;
    create_refresh(
        c,
        ns,
        "tgt-snapdb-refresh",
        "tgt-snapdb",
        "src-snapdb",
        json!({ "filestoreMethod": "snapshot" }),
    )
    .await;
    assert!(
        wait_for_phase(c, ns, "tgt-snapdb", OdooInstancePhase::CloningFromSource).await,
        "expected CloningFromSource"
    );

    let db_job = wait_for_refresh_sub_job(c, ns, "tgt-snapdb-refresh", "dbJobName").await;
    fake_volume_snapshot_ready(c, ns, "tgt-snapdb-refresh-src").await;
    wait_for_filestore_phase(c, ns, "tgt-snapdb-refresh", Phase::Running).await;
    fake_pvc_bound(c, ns, "tgt-snapdb-filestore-pvc").await;

    // PVC Bound, DB clone still running: no rename Job.
    for _ in 0..5 {
        touch_instance(c, ns, "tgt-snapdb").await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(
            refresh_status(c, ns, "tgt-snapdb-refresh")
                .await
                .filestore_job_name
                .is_none(),
            "rename Job launched while the DB clone was still loading"
        );
    }

    fake_job_succeeded(c, ns, &db_job).await;
    let fs_job = wait_for_refresh_sub_job(c, ns, "tgt-snapdb-refresh", "filestoreJobName").await;
    let temp_db = refresh_status(c, ns, "tgt-snapdb-refresh")
        .await
        .temp_db_name
        .expect("tempDbName recorded");
    let (_, mains) = job_containers(c, ns, &fs_job).await;
    assert_eq!(env_value(&mains[0], "DB_NAME"), Some(temp_db));
    // Neither the refresh nor the StorageClass asks for the per-file check.
    assert_eq!(
        env_value(&mains[0], "VERIFY_FILESTORE").as_deref(),
        Some("false")
    );

    source_ready.abort();
    Ok(())
}

/// The per-file check follows the annotation on the target's StorageClass,
/// and `spec.verifyFilestore` overrides it.  Runs on the copy path: the
/// target's class differs from the source's.
#[tokio::test]
async fn staging_refresh_verify_follows_storage_class_unless_overridden() -> anyhow::Result<()> {
    let ctx = TestContext::new("src-ver").await;
    let (c, ns) = (&ctx.client, ctx.ns.as_str());
    let source_ready = fast_track_to_running(&ctx, "src-ver-init").await;

    let class = format!("{ns}-verify");
    let classes: Api<StorageClass> = Api::all(c.clone());
    let sc: StorageClass = serde_json::from_value(json!({
        "apiVersion": "storage.k8s.io/v1",
        "kind": "StorageClass",
        "metadata": {
            "name": class,
            "annotations": { "bemade.org/verify-cloned-filestore": "true" },
        },
        "provisioner": "example.com/csi",
    }))
    .unwrap();
    classes.create(&PostParams::default(), &sc).await?;

    for (target, spec, expected) in [
        ("tgt-ver-class", json!({}), "true"),
        ("tgt-ver-off", json!({ "verifyFilestore": false }), "false"),
    ] {
        let refresh = format!("{target}-refresh");
        create_target(
            c,
            ns,
            target,
            json!({ "storageSize": "1Gi", "storageClass": class }),
        )
        .await;
        create_refresh(c, ns, &refresh, target, "src-ver", spec).await;
        let db_job = wait_for_refresh_sub_job(c, ns, &refresh, "dbJobName").await;
        fake_job_succeeded(c, ns, &db_job).await;
        let fs_job = wait_for_refresh_sub_job(c, ns, &refresh, "filestoreJobName").await;
        let (_, mains) = job_containers(c, ns, &fs_job).await;
        assert_eq!(
            env_value(&mains[0], "VERIFY_FILESTORE").as_deref(),
            Some(expected),
            "{target}"
        );
    }

    classes.delete(&class, &Default::default()).await?;
    source_ready.abort();
    Ok(())
}

/// A failed neutralize keeps the temp DB: the spec-drift retry re-runs the
/// final Job against it.  The live DB was never touched.
#[tokio::test]
async fn staging_refresh_neutralize_failure_keeps_temp_db() -> anyhow::Result<()> {
    let ctx = TestContext::new("src-neutfail").await;
    let (c, ns) = (&ctx.client, ctx.ns.as_str());
    let source_ready = fast_track_to_running(&ctx, "src-neutfail-init").await;
    let target = create_target(
        c,
        ns,
        "tgt-neutfail",
        json!({ "storageSize": "1Gi", "storageClass": "standard" }),
    )
    .await;
    let target_db = odoo_operator::helpers::db_name(&target);
    create_refresh(
        c,
        ns,
        "tgt-neutfail-refresh",
        "tgt-neutfail",
        "src-neutfail",
        json!({ "skipFilestore": true }),
    )
    .await;
    let db_job = wait_for_refresh_sub_job(c, ns, "tgt-neutfail-refresh", "dbJobName").await;
    let sweeps = mock_pg().refresh_temp_sweeps(&target_db);
    assert_eq!(sweeps, 1, "one sweep before the load");
    fake_job_succeeded(c, ns, &db_job).await;
    let neut_job =
        wait_for_refresh_sub_job(c, ns, "tgt-neutfail-refresh", "neutralizeJobName").await;
    fake_job_backoff_exhausted(c, ns, &neut_job).await;

    assert!(
        wait_for_phase(c, ns, "tgt-neutfail", OdooInstancePhase::InitFailed).await,
        "expected InitFailed after the neutralize Job failed"
    );
    assert_eq!(
        mock_pg().refresh_temp_sweeps(&target_db),
        sweeps,
        "the temp DB must survive a neutralize failure for the retry"
    );

    source_ready.abort();
    Ok(())
}

/// A refresh that fails before its final Job exists has no further use for
/// the temp DB (no retry path re-runs a DB or filestore step), so the
/// failure drops it.
#[tokio::test]
async fn staging_refresh_filestore_failure_drops_temp_db() -> anyhow::Result<()> {
    let ctx = TestContext::new("src-fsfail").await;
    let (c, ns) = (&ctx.client, ctx.ns.as_str());
    let source_ready = fast_track_to_running(&ctx, "src-fsfail-init").await;
    let target = create_target(
        c,
        ns,
        "tgt-fsfail",
        json!({ "storageSize": "1Gi", "storageClass": "standard" }),
    )
    .await;
    let target_db = odoo_operator::helpers::db_name(&target);
    create_refresh(
        c,
        ns,
        "tgt-fsfail-refresh",
        "tgt-fsfail",
        "src-fsfail",
        json!({ "filestoreMethod": "copy" }),
    )
    .await;
    let db_job = wait_for_refresh_sub_job(c, ns, "tgt-fsfail-refresh", "dbJobName").await;
    let sweeps = mock_pg().refresh_temp_sweeps(&target_db);
    fake_job_succeeded(c, ns, &db_job).await;
    let fs_job = wait_for_refresh_sub_job(c, ns, "tgt-fsfail-refresh", "filestoreJobName").await;
    fake_job_backoff_exhausted(c, ns, &fs_job).await;

    assert!(
        wait_for_phase(c, ns, "tgt-fsfail", OdooInstancePhase::InitFailed).await,
        "expected InitFailed after the filestore Job failed"
    );
    assert_eq!(
        mock_pg().refresh_temp_sweeps(&target_db),
        sweeps + 1,
        "the failed refresh must drop its temp DB"
    );
    assert!(
        refresh_status(c, ns, "tgt-fsfail-refresh")
            .await
            .neutralize_job_name
            .is_none(),
        "no final Job after a filestore failure"
    );

    source_ready.abort();
    Ok(())
}

/// Operator upgrade mid-refresh: a refresh whose DB clone Job an older
/// operator created (no `deferredCutover`) already renamed the clone into
/// the live name.  Its final Job must neutralize the live DB and not cut
/// over — there is no temp DB left to cut over, and pointing neutralize at
/// it would fail the refresh with an un-neutralized live DB.
#[tokio::test]
async fn staging_refresh_started_by_older_operator_neutralizes_live_db() -> anyhow::Result<()> {
    let ctx = TestContext::new("src-legacy").await;
    let (c, ns) = (&ctx.client, ctx.ns.as_str());
    let source_ready = fast_track_to_running(&ctx, "src-legacy-init").await;

    // The in-flight refresh as the older operator left it: DB clone done,
    // filestore skipped, no final Job yet.  Created before its target so
    // nothing reconciles it until the status is in place.
    create_refresh(
        c,
        ns,
        "tgt-legacy-refresh",
        "tgt-legacy",
        "src-legacy",
        json!({ "skipFilestore": true }),
    )
    .await;
    let refreshes: Api<OdooStagingRefreshJob> = Api::namespaced(c.clone(), ns);
    refreshes
        .patch_status(
            "tgt-legacy-refresh",
            &PatchParams::apply("odoo-operator-test"),
            &Patch::Merge(&json!({ "status": {
                "phase": "Running",
                "dbJobName": "tgt-legacy-refresh-db-old",
                "dbJobPhase": "Completed",
                "tempDbName": "odoo_legacy_refresh_0123abcd",
            }})),
        )
        .await?;
    let target = create_target_no_wait(
        c,
        ns,
        "tgt-legacy",
        json!({ "storageSize": "1Gi", "storageClass": "standard" }),
    )
    .await;
    let target_db = odoo_operator::helpers::db_name(&target);

    let neut_job = wait_for_refresh_sub_job(c, ns, "tgt-legacy-refresh", "neutralizeJobName").await;
    let (inits, mains) = job_containers(c, ns, &neut_job).await;
    assert!(inits.is_empty(), "no init container on a legacy refresh");
    assert_eq!(
        mains.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["neutralize"],
        "a legacy refresh has no cutover left to do"
    );
    assert_eq!(env_value(&mains[0], "DB_NAME"), Some(target_db));

    fake_job_succeeded(c, ns, &neut_job).await;
    assert!(
        wait_for_phase(c, ns, "tgt-legacy", OdooInstancePhase::Starting).await,
        "expected Starting after the legacy refresh's neutralize succeeded"
    );

    source_ready.abort();
    Ok(())
}
