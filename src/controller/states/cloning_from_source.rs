use async_trait::async_trait;
use k8s_openapi::api::{
    batch::v1::Job,
    core::v1::{
        Container, PersistentVolumeClaim, PersistentVolumeClaimVolumeSource, SecurityContext,
        TypedObjectReference, Volume, VolumeMount,
    },
    storage::v1::StorageClass,
};
use k8s_openapi::apimachinery::pkg::apis::meta::v1::{Condition, Time};
use kube::runtime::events::EventType;
use kube::{
    api::{Api, DeleteParams, Patch, PatchParams, PostParams, ResourceExt},
    core::ErrorResponse,
};
use kube_custom_resources_rs::snapshot_storage_k8s_io::v1::volumesnapshots::{
    VolumeSnapshot, VolumeSnapshotSource, VolumeSnapshotSpec,
};
use serde_json::json;
use tracing::info;

use crate::crd::odoo_staging_refresh_job::FilestoreMethod;
use crate::crd::odoo_staging_refresh_job::OdooStagingRefreshJob;
use crate::crd::shared::Phase;
use crate::error::{Error, Result};
use crate::{controller::child_resources, crd::odoo_instance::OdooInstance};

use super::{Context, ReconcileSnapshot, State};
use crate::controller::helpers::{
    apply_extra_env, controller_owner_ref, cron_depl_name, env, is_ephemeral, odoo_volume_mounts,
    pg_tools_image, secret_env, staging_mail_env_vars, OdooJobBuilder, FIELD_MANAGER,
};
use crate::controller::state_machine::scale_deployment;
use crate::helpers::sha256_hex;

const CLONE_DB_SCRIPT: &str = include_str!("../../../scripts/clone-db.sh");
const CLONE_FILESTORE_SCRIPT: &str = include_str!("../../../scripts/clone-filestore.sh");
const RENAME_FILESTORE_SCRIPT: &str = include_str!("../../../scripts/rename-filestore.sh");
/// Verification helpers shared by the rename and clone scripts.  Each script
/// sources this file when run from a checkout; in a Job pod it is prepended
/// to the script text instead (see `with_filestore_verify_lib`), since the
/// scripts reach the pod as a single `bash -c` string.
const FILESTORE_VERIFY_LIB: &str = include_str!("../../../scripts/filestore-verify.sh");
const NEUTRALIZE_SCRIPT: &str = include_str!("../../../scripts/neutralize.sh");
const CUTOVER_DB_SCRIPT: &str = include_str!("../../../scripts/cutover-db.sh");

/// Prepend the shared verification library to a filestore script, so the
/// Job's single `bash -c` command defines `verify_filestore` before the
/// script body runs.
fn with_filestore_verify_lib(script: &str) -> String {
    format!("{FILESTORE_VERIFY_LIB}\n{script}")
}

/// The point in time the snapshot-cloned filestore reflects, as RFC 3339 UTC.
///
/// The rename script requires every attachment last written before this
/// moment (minus a safety margin) and tolerates newer ones: the snapshot is
/// requested before the DB dump starts, so on a busy instance the dump
/// references attachments the snapshot never had.
///
/// Takes the EARLIER of the VolumeSnapshot's `metadata.creationTimestamp`
/// (when the snapshot was requested) and `status.creationTime` (what the CSI
/// driver reports from `CreateSnapshot`).  Earlier is the safe direction:
/// fewer attachments count as "newer", so the check only gets stricter.  It
/// also matters in practice — a driver that implements snapshots as a tree
/// walk (JuiceFS runs `juicefs clone`, minutes for a large filestore) may
/// report the walk's *end*, while only files that existed when it *began*
/// are guaranteed to be in the copy.  If the snapshot cannot be read, the
/// refresh CR's own creation time is used: the snapshot is always requested
/// after it, so it is a looser but still correct bound.
fn filestore_point_in_time(
    snap: Option<&VolumeSnapshot>,
    refresh: &OdooStagingRefreshJob,
) -> Option<String> {
    use chrono::{DateTime, SecondsFormat, Utc};
    let requested = snap
        .and_then(|s| s.metadata.creation_timestamp.as_ref())
        .map(|t| t.0);
    let taken = snap
        .and_then(|s| s.status.as_ref())
        .and_then(|st| st.creation_time.as_deref())
        .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
        .map(|t| t.with_timezone(&Utc));
    let pit = match (requested, taken) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
    .or_else(|| refresh.metadata.creation_timestamp.as_ref().map(|t| t.0))?;
    // Whole seconds, truncated: rounding down only makes the check stricter.
    Some(pit.to_rfc3339_opts(SecondsFormat::Secs, true))
}

/// How long the snapshot path's rename Job may keep retrying verification
/// while an asynchronous CSI populate lands (see `build_filestore_rename_job`),
/// unless `spec.activeDeadlineSeconds` says otherwise.
/// Populate time scales with file count: ~11 min was measured for 67k files,
/// so ~25 min for 150k; two hours covers roughly 700k files at that rate.
const RENAME_JOB_DEADLINE_SECS: i64 = 7200;

/// Kubernetes' Job pod-failure backoff (kube-controller-manager defaults):
/// retry n waits 10 s * 2^(n-1), capped at 6 min.
const JOB_BACKOFF_BASE_SECS: i64 = 10;
const JOB_BACKOFF_CAP_SECS: i64 = 360;
/// Retries worth about 41 days of backoff, so that counting them stays bounded
/// whatever deadline a refresh asks for.
const MAX_OUTLASTING_RETRIES: i32 = 10_000;

/// The smallest `backoffLimit` whose cumulative backoff delay reaches
/// `deadline_secs`, so that `activeDeadlineSeconds`, not the retry count, is
/// what ends a Job that keeps failing.  Pod run time only makes the deadline
/// arrive sooner, so ignoring it errs on the side of more retries.
///
/// For 7200 s: 10+20+40+80+160+320 = 630 s over the first six retries, then
/// 360 s each; 630 + 19*360 = 7470 s >= 7200 s, so 25 retries (26 pods).
const fn backoff_limit_outlasting(deadline_secs: i64) -> i32 {
    let mut retries = 0;
    let mut delay = JOB_BACKOFF_BASE_SECS;
    let mut waited = 0;
    while waited < deadline_secs && retries < MAX_OUTLASTING_RETRIES {
        waited += delay;
        retries += 1;
        delay = if delay * 2 > JOB_BACKOFF_CAP_SECS {
            JOB_BACKOFF_CAP_SECS
        } else {
            delay * 2
        };
    }
    retries
}

/// Number of hex characters of the image's sha256 we persist in the refresh
/// CR's `neutralizeJobImageHash` to detect spec drift on retry.  16 chars
/// (64 bits) is overkill for accidental-collision resistance but keeps the
/// field readable in `kubectl get -o yaml`.
const IMAGE_HASH_LEN: usize = 16;

/// Compute the short hash recorded in `neutralizeJobImageHash`.  The
/// neutralize retry path treats a mismatch between this and the live image
/// as a signal to recreate the failed Job with the corrected spec.
pub(crate) fn neutralize_image_hash(image: &str) -> String {
    let full = sha256_hex(image);
    full[..IMAGE_HASH_LEN.min(full.len())].to_string()
}

/// Outcome of `ensure_source_snapshot` — whether the dataSource is ready
/// to be referenced by a new PVC.
enum SourceSnapshotState {
    /// Snapshot exists, `readyToUse: true` — safe to recreate the dest PVC
    /// with `dataSourceRef → VolumeSnapshot/<name>`.
    Ready { name: String },
    /// Snapshot exists but `readyToUse` is `false` or `None` — caller should
    /// requeue and check again next reconcile.  The CSI driver will mark
    /// it ready when the underlying snapshot operation completes (instant
    /// for CephFS / RBD, seconds-to-minutes for JuiceFS depending on
    /// metadata engine + file count).
    Pending { name: String },
}

/// Ensure a `VolumeSnapshot` of the source filestore PVC exists and report
/// its readiness.
///
/// The snapshot is the **source of truth** for the staging refresh's
/// filestore — it pins a point-in-time view of production at the moment
/// the refresh started, so the new dest PVC can be cloned from it via
/// `dataSourceRef → VolumeSnapshot`.  This is the universal path: CephFS
/// CSI accepts both PVC-and snapshot dataSources for clones, but JuiceFS
/// CSI accepts **only** VolumeSnapshot — so always going through a
/// snapshot is the only way to support both backends with the same code
/// path.
///
/// Snapshot naming is keyed on the refresh CR's name (one snapshot per
/// refresh, persisted in `status.source_snapshot` for idempotency across
/// reconciles).  The snapshot is owned by the refresh CR so K8s GC cleans
/// it up if the refresh is deleted; on a successful refresh, the
/// `CompleteRefreshJob` transition action deletes it explicitly.
///
/// `volumeSnapshotClassName` is left unset — the cluster's default
/// snapshot class for the source PVC's CSI driver is used.  Each driver
/// in the cluster should have exactly one default class (annotated
/// `snapshot.storage.kubernetes.io/is-default-class: "true"`); without
/// that the API server returns an error which surfaces in the CR
/// `message` field for the user to fix.
async fn ensure_source_snapshot(
    ctx: &Context,
    refresh: &OdooStagingRefreshJob,
    source_pvc_name: &str,
) -> Result<SourceSnapshotState> {
    let ns = refresh.namespace().unwrap_or_default();
    let snapshots: Api<VolumeSnapshot> = Api::namespaced(ctx.client.clone(), &ns);

    // Convention: <refresh-crd>-src.  Deterministic per refresh CR so
    // we can always recompute the name even if status.sourceSnapshot
    // hasn't been persisted yet (or got cleared by an admin force-delete
    // of the snapshot mid-flight).
    let snap_name = format!("{}-src", refresh.name_any());

    // Idempotent create-or-adopt.  Three cases:
    //   1. Snapshot exists with this name and we're already tracking it
    //      → 409 from create, status.sourceSnapshot already set, no-op.
    //   2. Snapshot exists from a prior reconcile that crashed before
    //      patching status → 409 + status.sourceSnapshot empty.  Adopt
    //      and persist.
    //   3. Snapshot doesn't exist (fresh refresh, OR admin force-deleted
    //      the snapshot to recover from a stuck state) → create + persist.
    // This handles the case where status.sourceSnapshot points at a name
    // that no longer exists in the cluster: previous code returned
    // Pending forever because it only created on `recorded == None`.
    let snap = VolumeSnapshot {
        metadata: kube::api::ObjectMeta {
            name: Some(snap_name.clone()),
            namespace: Some(ns.clone()),
            owner_references: Some(vec![controller_owner_ref(refresh)]),
            ..Default::default()
        },
        spec: VolumeSnapshotSpec {
            source: VolumeSnapshotSource {
                persistent_volume_claim_name: Some(source_pvc_name.to_string()),
                volume_snapshot_content_name: None,
            },
            volume_snapshot_class_name: None,
        },
        status: None,
    };
    let created_now = match snapshots.create(&PostParams::default(), &snap).await {
        Ok(_) => {
            info!(
                crd_name = %refresh.name_any(),
                snapshot = %snap_name,
                source_pvc = %source_pvc_name,
                "created source VolumeSnapshot for staging refresh"
            );
            true
        }
        Err(kube::Error::Api(ErrorResponse { code: 409, .. })) => false,
        Err(e) => return Err(Error::Kube(e)),
    };

    let recorded = refresh
        .status
        .as_ref()
        .and_then(|s| s.source_snapshot.as_deref());
    if created_now || recorded != Some(snap_name.as_str()) {
        patch_refresh_status(
            &ctx.client,
            &ns,
            &refresh.name_any(),
            &json!({ "status": { "sourceSnapshot": &snap_name } }),
        )
        .await?;
    }

    // Check readiness.  `readyToUse: true` means the CSI driver has
    // finished snapshot creation; the snapshot can be referenced by a new
    // PVC.  Anything else (None, false, transient lookup miss) → not
    // ready, requeue.
    match snapshots.get_opt(&snap_name).await? {
        Some(s) => {
            let ready = s
                .status
                .as_ref()
                .and_then(|st| st.ready_to_use)
                .unwrap_or(false);
            if ready {
                Ok(SourceSnapshotState::Ready { name: snap_name })
            } else {
                Ok(SourceSnapshotState::Pending { name: snap_name })
            }
        }
        None => {
            // Race: we just created it but the read-after-write hasn't
            // settled.  Pending; next reconcile will see it.
            Ok(SourceSnapshotState::Pending { name: snap_name })
        }
    }
}

/// Delete the source `VolumeSnapshot` recorded on a refresh CR's status.
/// Best-effort — 404 is the expected case once K8s GC has run.
pub async fn delete_source_snapshot(ctx: &Context, ns: &str, snapshot_name: &str) -> Result<()> {
    let snapshots: Api<VolumeSnapshot> = Api::namespaced(ctx.client.clone(), ns);
    match snapshots
        .delete(snapshot_name, &DeleteParams::background())
        .await
    {
        Ok(_) => Ok(()),
        Err(kube::Error::Api(ErrorResponse { code: 404, .. })) => Ok(()),
        Err(e) => Err(Error::Kube(e)),
    }
}

/// Drop the temp DB of a refresh that failed before its final Job existed.
///
/// Called from the `FailRefreshJob` transition action.  Where the temp DB of
/// a failed refresh goes:
/// - DB clone failed: `clone-db.sh`'s EXIT trap already dropped it.
/// - Filestore step failed (no final Job yet): nothing will ever use the
///   temp DB again — no retry path re-runs the DB or filestore step — and
///   it is an un-neutralized production copy, so drop it here.
/// - Final Job failed (neutralize or cutover): keep it.  The spec-drift
///   retry (`maybe_retry_failed_neutralize`) re-creates the final Job
///   against it.  If no retry comes, the instance's next refresh sweeps it
///   (`drop_refresh_temp_databases` before its own load).
///
/// Best-effort: an error is logged, never returned, so cleanup can't hold
/// the instance out of InitFailed.
pub async fn drop_temp_db_of_failed_refresh(
    instance: &OdooInstance,
    ctx: &Context,
    refresh: &OdooStagingRefreshJob,
) {
    let status = refresh.status.as_ref();
    if status
        .and_then(|s| s.neutralize_job_name.as_deref())
        .is_some()
        || status.and_then(|s| s.temp_db_name.as_deref()).is_none()
    {
        return;
    }
    let ns = instance.namespace().unwrap_or_default();
    let target_db = crate::helpers::db_name(instance);
    let result = async {
        let (_, pg) = super::super::odoo_instance::load_postgres_cluster(ctx, instance).await?;
        let (user, pass) =
            child_resources::read_odoo_credentials(&ctx.client, &ns, &instance.name_any()).await?;
        ctx.postgres
            .drop_refresh_temp_databases(&pg, &user, &pass, &target_db)
            .await
    }
    .await;
    match result {
        Ok(dropped) => info!(
            crd_name = %refresh.name_any(),
            ?dropped,
            "dropped temp DB of failed staging refresh"
        ),
        Err(e) => tracing::warn!(
            crd_name = %refresh.name_any(),
            error = %e,
            "failed to drop temp DB of failed staging refresh; the next refresh sweeps it"
        ),
    }
}

/// CloningFromSource: orchestrates the three-Job refresh pipeline.
///
/// Step 1: scale staging web+cron to 0 (same as Initializing / Restoring).
/// Step 2: if not yet created, spawn the DB clone Job (into the temp DB)
///         and, once it has succeeded, the filestore step: both filestore
///         paths verify against the clone's `ir_attachment`, so they read
///         the temp DB and wait for it to be fully loaded.  (The snapshot
///         path's VolumeSnapshot + PVC recreate still overlap the DB load;
///         only its rename Job waits.)
/// Step 3: when both succeed, spawn the final Job: neutralize the temp DB,
///         then cut it over into the live name (see `build_final_job`).
///         Until then the previous staging DB is untouched.  The aggregate
///         `refresh_job` in the snapshot goes `Succeeded` when the final
///         Job succeeds, and the state machine transitions
///         CloningFromSource → Starting.
///
/// V1 constraint: source and target instances must be in the same
/// Kubernetes namespace.  Cross-namespace filestore copy requires a
/// network-based rsync path that's deferred to a follow-up.
pub struct CloningFromSource;

#[async_trait]
impl State for CloningFromSource {
    async fn ensure(
        &self,
        instance: &OdooInstance,
        ctx: &Context,
        snap: &ReconcileSnapshot,
    ) -> Result<()> {
        let ns = instance.namespace().unwrap_or_default();
        let inst_name = instance.name_any();
        scale_deployment(&ctx.client, &inst_name, &ns, 0).await?;
        scale_deployment(&ctx.client, cron_depl_name(instance).as_str(), &ns, 0).await?;

        let Some(refresh) = snap.active_refresh_job.as_ref() else {
            return Ok(());
        };

        let source_ns = refresh
            .spec
            .source
            .instance_namespace
            .as_deref()
            .unwrap_or(ns.as_str());
        if source_ns != ns.as_str() {
            // V1 limitation — surfaced in the CR status for the user.
            patch_refresh_message(
                &ctx.client,
                &ns,
                &refresh.name_any(),
                "cross-namespace staging refresh is not supported in v1 — \
                 source and target must share a namespace",
            )
            .await?;
            return Err(Error::Config(
                "staging refresh source instance must be in the same namespace as target".into(),
            ));
        }

        let source_name = &refresh.spec.source.instance_name;
        let source_instances: Api<OdooInstance> = Api::namespaced(ctx.client.clone(), source_ns);
        let source_instance = match source_instances.get(source_name).await {
            Ok(inst) => inst,
            Err(e) => {
                patch_refresh_message(
                    &ctx.client,
                    &ns,
                    &refresh.name_any(),
                    &format!("source OdooInstance {source_name} not found: {e}"),
                )
                .await?;
                return Err(Error::Kube(e));
            }
        };

        let source_db = crate::helpers::db_name(&source_instance);
        let target_db = crate::helpers::db_name(instance);
        let source_conf = format!("{source_name}-odoo-conf");
        let target_conf = format!("{inst_name}-odoo-conf");
        let image = instance
            .spec
            .image
            .as_deref()
            .unwrap_or(&ctx.defaults.odoo_image);

        // ── Step 2a: DB clone Job ─────────────────────────────────────
        if refresh
            .status
            .as_ref()
            .and_then(|s| s.db_job_name.as_deref())
            .is_none()
        {
            // Stable across reconciles on the same CR, so `recreate_database`
            // below replaces a leftover temp DB from a failed prior attempt
            // instead of stacking one.
            let uid = refresh.metadata.uid.as_deref().unwrap_or("norun");
            let temp_db = crate::helpers::refresh_temp_db_name(&target_db, uid);

            // Detect PG server majors on both source and target clusters and
            // run clone-db.sh with a pg client image whose tools are ≥ both
            // server majors. Using the Odoo image's pg_dump (16.x) against a
            // PG18 server fails outright. Failure to probe aborts the refresh
            // — we can't clone a cluster we can't reach.
            let (_, src_pg) =
                super::super::odoo_instance::load_postgres_cluster(ctx, &source_instance).await?;
            let (_, tgt_pg) =
                super::super::odoo_instance::load_postgres_cluster(ctx, instance).await?;
            let src_major = ctx.postgres.detect_server_major_version(&src_pg).await?;
            let tgt_major = ctx.postgres.detect_server_major_version(&tgt_pg).await?;
            let db_image = pg_tools_image(src_major.max(tgt_major));
            info!(
                crd_name = %refresh.name_any(),
                src_major, tgt_major, %db_image,
                "selected pg client image for staging refresh DB clone"
            );

            // Prepare the temp DB here rather than in clone-db.sh. The dump
            // recreates Odoo's trigram indexes over `unaccent(...)` but not
            // the IMMUTABLE flag they depend on (pg_dump does not dump the
            // volatility of an extension member function), and setting it
            // needs the admin connection, which the clone Job does not get.
            // Without it the load aborts with "functions in index expression
            // must be marked IMMUTABLE". unaccent is wanted when either side
            // wants it: the source's dump brings it along regardless.
            //
            // Except when the source provides unaccent its own way (Odoo.sh:
            // the extension in its own schema behind an IMMUTABLE wrapper in
            // `public`). The dump then defines that wrapper, already
            // IMMUTABLE, and an extension created here in `public` would
            // collide with it — so leave unaccent to the dump.
            let (src_user, src_pass) =
                child_resources::read_odoo_credentials(&ctx.client, source_ns, source_name).await?;
            let custom_unaccent = ctx
                .postgres
                .has_custom_unaccent(&src_pg, &src_user, &src_pass, &source_db)
                .await?;
            let (tgt_user, tgt_pass) =
                child_resources::read_odoo_credentials(&ctx.client, &ns, &inst_name).await?;
            // Temp DBs other refreshes of this instance left behind: a failed
            // final Job keeps its temp DB for the neutralize retry, and a
            // refresh CR can be deleted or pruned before anything drops it.
            // This refresh supersedes all of them.
            let swept = ctx
                .postgres
                .drop_refresh_temp_databases(&tgt_pg, &tgt_user, &tgt_pass, &target_db)
                .await?;
            if !swept.is_empty() {
                info!(
                    crd_name = %refresh.name_any(),
                    ?swept,
                    "dropped leftover staging-refresh temp databases"
                );
            }
            ctx.postgres
                .recreate_database(&tgt_pg, &tgt_user, &tgt_pass, &temp_db)
                .await?;
            let with_unaccent = !custom_unaccent
                && (crate::helpers::wants_unaccent(instance)
                    || crate::helpers::wants_unaccent(&source_instance));
            if custom_unaccent {
                info!(
                    crd_name = %refresh.name_any(),
                    "source provides unaccent outside the extension's default layout; \
                     leaving it to the dump"
                );
            }
            ctx.postgres
                .ensure_extensions(&tgt_pg, &tgt_user, &tgt_pass, &temp_db, with_unaccent)
                .await?;

            // Record, before the clone exists, that it stays in the temp DB:
            // the final Job reads `deferredCutover` to know there is a cutover
            // to do.  An API server still serving an older CRD schema prunes
            // the field, and the refresh would then take the legacy path —
            // neutralize the old staging DB and never swap the clone in.
            // Refuse to start rather than complete with stale data.
            let refresh_api: Api<OdooStagingRefreshJob> = Api::namespaced(ctx.client.clone(), &ns);
            let echoed = refresh_api
                .patch_status(
                    &refresh.name_any(),
                    &PatchParams::apply(FIELD_MANAGER),
                    &Patch::Merge(&json!({ "status": { "deferredCutover": true } })),
                )
                .await?;
            if echoed.status.and_then(|s| s.deferred_cutover) != Some(true) {
                let msg = "the OdooStagingRefreshJob CRD is older than the operator \
                           (status.deferredCutover is not stored); upgrade the CRDs \
                           before refreshing";
                patch_refresh_message(&ctx.client, &ns, &refresh.name_any(), msg).await?;
                return Err(Error::Config(msg.into()));
            }

            let job = build_db_clone_job(
                &refresh.name_any(),
                &ns,
                &db_image,
                instance,
                refresh,
                &source_conf,
                &target_conf,
                &source_db,
                &target_db,
                &temp_db,
            );
            let jobs_api: Api<Job> = Api::namespaced(ctx.client.clone(), &ns);
            let created = jobs_api.create(&PostParams::default(), &job).await?;
            let k8s_job_name = created.name_any();
            info!(
                crd_name = %refresh.name_any(),
                %k8s_job_name,
                "created DB clone job"
            );
            patch_refresh_status(
                &ctx.client,
                &ns,
                &refresh.name_any(),
                &json!({
                    "status": {
                        "phase": "Running",
                        "dbJobName": &k8s_job_name,
                        "tempDbName": &temp_db,
                        "startTime": crate::helpers::utc_now_odoo(),
                    }
                }),
            )
            .await?;
        }

        // Where the clone lives until the final Job cuts it over: the temp
        // DB, on a refresh whose DB clone Job this operator created
        // (`deferredCutover`).  On a refresh an older operator started, the
        // DB clone Job renamed the temp DB into the live name itself, so the
        // clone is already in the live DB and there is no cutover left to do.
        // (On the tick that creates the DB clone Job `refresh` predates the
        // status patch above, but `db_done` is then false, so nothing below
        // acts on the stale view.)
        let temp_db: Option<&str> = refresh
            .status
            .as_ref()
            .filter(|s| s.deferred_cutover == Some(true))
            .and_then(|s| s.temp_db_name.as_deref());
        let cloned_db = temp_db.unwrap_or(target_db.as_str());
        let jobs_api: Api<Job> = Api::namespaced(ctx.client.clone(), &ns);
        let db_done = sub_job_succeeded(
            &jobs_api,
            refresh
                .status
                .as_ref()
                .and_then(|s| s.db_job_name.as_deref()),
            refresh
                .status
                .as_ref()
                .and_then(|s| s.db_job_phase.as_ref()),
        )
        .await;

        // ── Step 2b: filestore step (unless skipped) ──────────────────
        // Mode-agnostic gate: the start guard and completion check both
        // ride on `filestore_phase`, set to Running once kickoff succeeds
        // and Completed/Failed when the underlying work terminates.
        // `skipFilestore` or an emptyDir on either end skips the step; see
        // `filestore_skip_reason`.
        let filestore_skip = filestore_skip_reason(refresh, instance, &source_instance);
        let filestore_skipped = filestore_skip.is_some();

        // Record the skip as Completed: the status roll-up in
        // `state_machine.rs` only knows `skipFilestore`, and for an ephemeral
        // skip it would find neither a phase nor a Job and keep the refresh
        // Active forever.  Completed alone, though, reads exactly like a
        // filestore copy that ran and finished (#203), so also say why — in
        // a condition (durable: a later failure overwrites `message`), in
        // `message`, and as an Event.  Once, while the phase is still unset.
        if let Some((reason, why)) = filestore_skip.as_ref() {
            if refresh
                .status
                .as_ref()
                .and_then(|s| s.filestore_phase.as_ref())
                .is_none()
            {
                let mut conditions: Vec<_> = refresh
                    .status
                    .as_ref()
                    .map(|s| s.conditions.clone())
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|c| c.type_ != "FilestoreSkipped")
                    .collect();
                conditions.push(Condition {
                    type_: "FilestoreSkipped".into(),
                    status: "True".into(),
                    reason: (*reason).into(),
                    message: why.clone(),
                    last_transition_time: Time(chrono::Utc::now()),
                    observed_generation: refresh.metadata.generation,
                });
                patch_refresh_status(
                    &ctx.client,
                    &ns,
                    &refresh.name_any(),
                    &json!({"status": {
                        "filestorePhase": Phase::Completed,
                        "message": format!("filestore skipped: {why}"),
                        "conditions": conditions,
                    }}),
                )
                .await?;
                crate::controller::odoo_instance::publish_event(
                    ctx,
                    refresh,
                    EventType::Normal,
                    "FilestoreSkipped",
                    "CloneFilestore",
                    Some(format!("filestore not copied: {why}")),
                )
                .await;
            }
        }

        if !filestore_skipped
            && refresh
                .status
                .as_ref()
                .and_then(|s| s.filestore_phase.as_ref())
                .is_none()
        {
            let source_pvc = format!("{source_name}-filestore-pvc");
            let use_copy = refresh.spec.filestore_method == FilestoreMethod::Copy
                || (refresh.spec.filestore_method == FilestoreMethod::Auto
                    && !can_refresh_with_snapshot(&source_instance, instance));
            if use_copy && !db_done {
                // The copy Job may verify the copied tree against the clone's
                // `ir_attachment`, which is complete only once the DB clone
                // succeeded, and is in the temp DB (`cloned_db`) until the
                // cutover; the live DB still holds the old staging data.
                // So the copy waits for the DB load instead of running in
                // parallel with it.  `filestorePhase` stays unset, which
                // brings us back here next tick.
                tracing::debug!(
                    crd_name = %refresh.name_any(),
                    "filestore copy waits for the DB clone to succeed"
                );
            } else if use_copy {
                let verify = verify_cloned_filestore(&ctx.client, refresh, instance).await?;
                let job = build_filestore_clone_job(
                    &refresh.name_any(),
                    &ns,
                    image,
                    instance,
                    refresh,
                    &source_pvc,
                    &source_db,
                    &target_db,
                    &target_conf,
                    // Verify against the DB the clone is in: the temp DB until
                    // the cutover (target_db on a legacy, pre-deferred-cutover
                    // refresh, whose clone Job already cut over).
                    cloned_db,
                    verify,
                );
                let jobs_api: Api<Job> = Api::namespaced(ctx.client.clone(), &ns);
                let created = jobs_api.create(&PostParams::default(), &job).await?;
                let k8s_job_name = created.name_any();
                info!(
                    crd_name = %refresh.name_any(),
                    %k8s_job_name,
                    "created filestore clone job"
                );
                patch_refresh_status(
                    &ctx.client,
                    &ns,
                    &refresh.name_any(),
                    &json!({
                        "status": {
                            "filestoreJobName": &k8s_job_name,
                            "filestorePhase": Phase::Running,
                        }
                    }),
                )
                .await?;
            } else {
                // Snapshot path: take a VolumeSnapshot of the source PVC,
                // wait for it to be ready, then recreate the dest PVC with
                // dataSourceRef → VolumeSnapshot.  Going via a snapshot is
                // the universal CSI path: CephFS accepts both PVC and
                // snapshot dataSources, but JuiceFS only accepts snapshot
                // (`only VolumeSnapshot data source is supported, got
                // PersistentVolumeClaim`), so PVC→PVC clone breaks JuiceFS
                // refreshes outright.  Single code path → both backends.
                //
                // Done in three reconcile-amenable steps so we don't
                // block the controller:
                //   tick A: ensure source snapshot exists; if not Ready,
                //           bail (next tick checks again).  Snapshot
                //           creation is instant on CephFS, may take
                //           seconds-to-minutes on JuiceFS depending on
                //           file count and metadata engine speed.
                //   tick B: snapshot Ready → delete the existing dest PVC.
                //           If still terminating, bail.
                //   tick C: dest PVC is gone → create it with
                //           dataSourceRef → VolumeSnapshot, patch
                //           filestorePhase Running.  Settle block then
                //           waits for Bound.
                // Patching Running before all three steps complete would
                // let the settle block see a stale `Bound` and mark the
                // step Completed before the new clone is actually live.
                let source_pvc = format!("{source_name}-filestore-pvc");
                let snap_state = ensure_source_snapshot(ctx, refresh, &source_pvc).await?;
                let snap_name = match snap_state {
                    SourceSnapshotState::Ready { name } => name,
                    SourceSnapshotState::Pending { name } => {
                        info!(
                            crd_name = %refresh.name_any(),
                            snapshot = %name,
                            "source VolumeSnapshot not yet readyToUse; waiting"
                        );
                        return Ok(());
                    }
                };

                let target_pvc = format!("{inst_name}-filestore-pvc");
                let pvcs: Api<PersistentVolumeClaim> = Api::namespaced(ctx.client.clone(), &ns);
                // Background delete (the default): PVCs don't have
                // OwnerReference dependents, so foreground propagation
                // would only add a `foregroundDeletion` finalizer that
                // kube-controller-manager has to strip — pointless on a
                // real cluster and a deadlock in envtest, which has no
                // GC controller.
                if let Err(e) = pvcs
                    .delete(target_pvc.as_str(), &DeleteParams::default())
                    .await
                {
                    if !matches!(&e, kube::Error::Api(ErrorResponse { code: 404, .. })) {
                        return Err(e.into());
                    }
                }
                match pvcs.get_opt(target_pvc.as_str()).await? {
                    Some(existing) if existing.metadata.deletion_timestamp.is_some() => {
                        info!(
                            crd_name = %refresh.name_any(),
                            pvc = %target_pvc,
                            "old staging filestore PVC still terminating; waiting before recreate"
                        );
                        return Ok(());
                    }
                    _ => {}
                }
                let oref = controller_owner_ref(instance);
                let snap_data_source = TypedObjectReference {
                    api_group: Some("snapshot.storage.k8s.io".to_string()),
                    kind: "VolumeSnapshot".to_string(),
                    name: snap_name.clone(),
                    namespace: None,
                };
                child_resources::ensure_filestore_pvc(
                    &ctx.client,
                    &ns,
                    &inst_name,
                    instance,
                    ctx,
                    &oref,
                    Some(snap_data_source),
                )
                .await?;
                info!(
                    crd_name = %refresh.name_any(),
                    pvc = %target_pvc,
                    snapshot = %snap_name,
                    "kicked off filestore snapshot/clone PVC recreate"
                );
                patch_refresh_status(
                    &ctx.client,
                    &ns,
                    &refresh.name_any(),
                    &json!({
                        "status": {
                            "filestorePhase": Phase::Running,
                        }
                    }),
                )
                .await?;
            }
        }

        // ── Step 2c: settle filestore_phase from underlying signal ────
        if matches!(
            refresh
                .status
                .as_ref()
                .and_then(|s| s.filestore_phase.as_ref()),
            Some(Phase::Running)
        ) {
            if refresh
                .status
                .as_ref()
                .and_then(|s| s.filestore_job_name.as_deref())
                .is_some()
            {
                // A filestore Job is in flight — the Copy path's clone Job,
                // or the Snapshot path's post-clone rename Job (launched in
                // the `else` branch below once its name is recorded).  Either
                // way, mirror the Job's recorded terminal phase onto
                // `filestore_phase`.
                let terminal = match refresh
                    .status
                    .as_ref()
                    .and_then(|s| s.filestore_job_phase.as_ref())
                {
                    Some(Phase::Completed) => Some(Phase::Completed),
                    Some(Phase::Failed) => Some(Phase::Failed),
                    _ => None,
                };
                if let Some(p) = terminal {
                    patch_refresh_status(
                        &ctx.client,
                        &ns,
                        &refresh.name_any(),
                        &json!({"status": {"filestorePhase": p}}),
                    )
                    .await?;
                }
            } else {
                // Snapshot path: the dest PVC was recreated from the source
                // VolumeSnapshot but no rename Job exists yet.  The clone is
                // byte-for-byte, so the filestore landed under the *source*
                // DB name — Odoo on the target resolves
                // `filestore/<target_db>` and would find nothing (every
                // ir.attachment 500s).  Once the new PVC is Bound (so it can
                // be mounted) launch a Job that renames
                // `filestore/<src_db>` → `filestore/<tgt_db>` in place.
                // Recording its name routes subsequent ticks through the
                // mirror branch above, which settles `filestore_phase` when
                // the rename Job terminates.  Require no `deletionTimestamp`
                // so a still-terminating old PVC can't masquerade as the
                // recreated one, and wait for Bound so the Job's pod doesn't
                // sit Pending on an absent volume.
                //
                // The rename Job may verify the filestore against the clone's
                // `ir_attachment`, so it also waits for the DB clone to have
                // succeeded (a still-loading clone has a partial
                // ir_attachment) and reads the DB the clone is in: the temp
                // DB, since the live DB still holds the previous staging data
                // until the cutover.
                let pvcs: Api<PersistentVolumeClaim> = Api::namespaced(ctx.client.clone(), &ns);
                let target_pvc = format!("{inst_name}-filestore-pvc");
                let bound = matches!(
                    pvcs.get(target_pvc.as_str()).await,
                    Ok(pvc)
                        if pvc.metadata.deletion_timestamp.is_none()
                            && pvc.status.as_ref().and_then(|s| s.phase.as_deref())
                                == Some("Bound")
                );
                if bound && db_done {
                    let snapshots: Api<VolumeSnapshot> = Api::namespaced(ctx.client.clone(), &ns);
                    let snap_name = refresh
                        .status
                        .as_ref()
                        .and_then(|s| s.source_snapshot.clone())
                        .unwrap_or_else(|| format!("{}-src", refresh.name_any()));
                    let snap = snapshots.get_opt(&snap_name).await.ok().flatten();
                    let filestore_pit = filestore_point_in_time(snap.as_ref(), refresh);
                    let verify = verify_cloned_filestore(&ctx.client, refresh, instance).await?;
                    let job = build_filestore_rename_job(
                        &refresh.name_any(),
                        &ns,
                        image,
                        instance,
                        refresh,
                        &target_conf,
                        &source_db,
                        &target_db,
                        cloned_db,
                        filestore_pit.as_deref(),
                        verify,
                    );
                    let jobs_api: Api<Job> = Api::namespaced(ctx.client.clone(), &ns);
                    let created = jobs_api.create(&PostParams::default(), &job).await?;
                    let k8s_job_name = created.name_any();
                    info!(
                        crd_name = %refresh.name_any(),
                        %k8s_job_name,
                        "created filestore rename job (snapshot path)"
                    );
                    patch_refresh_status(
                        &ctx.client,
                        &ns,
                        &refresh.name_any(),
                        &json!({"status": {"filestoreJobName": &k8s_job_name}}),
                    )
                    .await?;
                }
            }
        }

        // ── Step 3: final Job — neutralize, then cut over ─────────────
        // Runs once both the DB clone and the filestore step succeeded.  Its
        // status slot is `neutralizeJobName` whether or not it neutralizes:
        // the roll-up in `state_machine.rs` completes the refresh when it
        // succeeds, and the spec-drift retry re-creates it after a failure.
        let fs_done = filestore_skipped
            || matches!(
                refresh
                    .status
                    .as_ref()
                    .and_then(|s| s.filestore_phase.as_ref()),
                Some(Phase::Completed)
            );
        if db_done
            && fs_done
            && refresh
                .status
                .as_ref()
                .and_then(|s| s.neutralize_job_name.as_deref())
                .is_none()
        {
            match build_final_job(
                &refresh.name_any(),
                &ns,
                image,
                instance,
                refresh,
                &target_conf,
                &target_db,
                temp_db,
                &ctx.defaults,
            ) {
                Some(job) => {
                    let created = jobs_api.create(&PostParams::default(), &job).await?;
                    let k8s_job_name = created.name_any();
                    info!(
                        crd_name = %refresh.name_any(),
                        %k8s_job_name,
                        neutralize = refresh.spec.neutralize,
                        cutover = temp_db.is_some(),
                        "created final (neutralize/cutover) job"
                    );
                    patch_refresh_status(
                        &ctx.client,
                        &ns,
                        &refresh.name_any(),
                        &json!({
                            "status": {
                                "neutralizeJobName": &k8s_job_name,
                                "neutralizeJobImageHash": neutralize_image_hash(image),
                            }
                        }),
                    )
                    .await?;
                }
                None => {
                    // Nothing left to do: neutralize disabled on a refresh an
                    // older operator started, whose DB clone Job already cut
                    // over.  Record the step as done so the roll-up completes.
                    patch_refresh_status(
                        &ctx.client,
                        &ns,
                        &refresh.name_any(),
                        &json!({
                            "status": {
                                "neutralizeJobName":
                                    format!("{}-neutralize-skipped", refresh.name_any()),
                                "neutralizeJobPhase": Phase::Completed,
                            }
                        }),
                    )
                    .await?;
                }
            }
        }

        Ok(())
    }
}

/// Has a refresh sub-Job reached a successful terminal state?
///
/// Prefers the recorded `Phase::Completed` on the parent CR (set by the
/// snapshot builder once a terminal status is observed) so this gate
/// keeps returning `true` even after the underlying batch/v1 Job is
/// garbage-collected by `ttlSecondsAfterFinished` while siblings are
/// still in flight.  Falls back to a live K8s lookup when no record
/// exists yet.
async fn sub_job_succeeded(
    jobs_api: &Api<Job>,
    name: Option<&str>,
    recorded_phase: Option<&Phase>,
) -> bool {
    if matches!(recorded_phase, Some(Phase::Completed)) {
        return true;
    }
    let Some(name) = name else {
        return false;
    };
    match jobs_api.get(name).await {
        Ok(job) => job.status.as_ref().and_then(|s| s.succeeded).unwrap_or(0) > 0,
        Err(_) => false,
    }
}

async fn patch_refresh_status(
    client: &kube::Client,
    ns: &str,
    name: &str,
    patch: &serde_json::Value,
) -> Result<()> {
    let api: Api<OdooStagingRefreshJob> = Api::namespaced(client.clone(), ns);
    api.patch_status(
        name,
        &PatchParams::apply(FIELD_MANAGER),
        &Patch::Merge(patch),
    )
    .await?;
    Ok(())
}

async fn patch_refresh_message(
    client: &kube::Client,
    ns: &str,
    name: &str,
    msg: &str,
) -> Result<()> {
    patch_refresh_status(client, ns, name, &json!({ "status": { "message": msg } })).await
}

#[allow(clippy::too_many_arguments)]
fn build_db_clone_job(
    crd_name: &str,
    ns: &str,
    image: &str,
    instance: &OdooInstance,
    refresh: &OdooStagingRefreshJob,
    source_conf: &str,
    target_conf: &str,
    source_db: &str,
    target_db: &str,
    temp_db: &str,
) -> Job {
    let envs = vec![
        secret_env("SRC_HOST", source_conf, "db_host"),
        secret_env("SRC_PORT", source_conf, "db_port"),
        secret_env("SRC_USER", source_conf, "db_user"),
        secret_env("SRC_PASSWORD", source_conf, "db_password"),
        env("SRC_DB", source_db),
        secret_env("TGT_HOST", target_conf, "db_host"),
        secret_env("TGT_PORT", target_conf, "db_port"),
        secret_env("TGT_USER", target_conf, "db_user"),
        secret_env("TGT_PASSWORD", target_conf, "db_password"),
        env("TGT_DB", target_db),
        env("TEMP_DB", temp_db),
    ];
    OdooJobBuilder::new(&format!("{crd_name}-db-"), ns, refresh, instance)
        .active_deadline(refresh.spec.active_deadline_seconds.unwrap_or(3600))
        .without_standard_volumes()
        .containers(vec![Container {
            name: "clone-db".into(),
            image: Some(image.into()),
            command: Some(vec!["/bin/sh".into(), "-c".into(), CLONE_DB_SCRIPT.into()]),
            env: Some(envs),
            ..Default::default()
        }])
        .build()
}

/// Copy-path filestore step: copy the source filestore PVC's
/// `filestore/<src_db>` into the target PVC as `filestore/<tgt_db>`,
/// replacing (not merging into) what is there, after verifying the copy.
///
/// `verify_db` is the database whose `ir_attachment` rows the copy must
/// satisfy (`DB_NAME` in the script).  It is the one seam for which database
/// that is: today the caller passes the target database.
#[allow(clippy::too_many_arguments)]
fn build_filestore_clone_job(
    crd_name: &str,
    ns: &str,
    image: &str,
    instance: &OdooInstance,
    refresh: &OdooStagingRefreshJob,
    source_pvc: &str,
    source_db: &str,
    target_db: &str,
    target_conf: &str,
    verify_db: &str,
    verify: bool,
) -> Job {
    // Target filestore is already in the standard odoo_volumes() set; we
    // just need to add a second mount for the source PVC (read-only).
    let src_vol = Volume {
        name: "source-filestore".into(),
        persistent_volume_claim: Some(PersistentVolumeClaimVolumeSource {
            claim_name: source_pvc.into(),
            read_only: Some(true),
        }),
        ..Default::default()
    };

    let src_mount = VolumeMount {
        name: "source-filestore".into(),
        mount_path: "/src".into(),
        read_only: Some(true),
        ..Default::default()
    };
    // Standard target mount is /var/lib/odoo (via odoo_volume_mounts())
    let envs = vec![
        env("SRC_FILESTORE", "/src"),
        env("TGT_FILESTORE", "/var/lib/odoo"),
        env("SRC_DB", source_db),
        env("TGT_DB", target_db),
        // The script copies into a sibling dir, verifies the copy against
        // `verify_db`'s ir_attachment (every file if `verify`, else only when
        // the source tree is absent), and only then swaps it in.  The
        // connection comes from the target conf, like the rename Job's.
        env("VERIFY_FILESTORE", if verify { "true" } else { "false" }),
        env("DB_NAME", verify_db),
        secret_env("HOST", target_conf, "db_host"),
        secret_env("PORT", target_conf, "db_port"),
        secret_env("USER", target_conf, "db_user"),
        secret_env("PASSWORD", target_conf, "db_password"),
    ];
    let mut mounts = odoo_volume_mounts();
    mounts.push(src_mount);
    OdooJobBuilder::new(&format!("{crd_name}-fs-"), ns, refresh, instance)
        .active_deadline(refresh.spec.active_deadline_seconds.unwrap_or(7200))
        .extra_volumes(vec![src_vol])
        .containers(vec![Container {
            name: "clone-filestore".into(),
            image: Some(image.into()),
            command: Some(vec![
                "/bin/bash".into(),
                "-c".into(),
                with_filestore_verify_lib(CLONE_FILESTORE_SCRIPT),
            ]),
            env: Some(envs),
            volume_mounts: Some(mounts),
            ..Default::default()
        }])
        .build()
}

/// Snapshot-path filestore reconcile: rename `filestore/<src_db>` →
/// `filestore/<tgt_db>` in place on the recreated dest PVC.
///
/// The snapshot clone (`dataSourceRef → VolumeSnapshot`) copies the source
/// filestore PVC byte-for-byte, so the filestore lands under the source DB
/// name.  Only the target PVC is mounted (the standard `/var/lib/odoo`
/// mount via `odoo_volume_mounts()`) — the rename is within that one
/// volume, so no source PVC is needed.  This is the snapshot-path
/// equivalent of `build_filestore_clone_job`, which maps SRC_DB → TGT_DB at
/// copy time; the snapshot path can't map at copy time (the CSI clone is
/// opaque), so it reconciles the directory name afterward.
///
/// The container runs as root, overriding the pod-level uid-100 context
/// from `OdooJobBuilder`: the CSI clone can hand the tree back `root:root`
/// (JuiceFS CSI < v0.31.6 clones without `-p`) and kubelet skips fsGroup
/// on that RWX mount, so as uid 100 the `mv` dies with EACCES.  Before it
/// exits the script hands the mount root and the filestore folders back to
/// 100:101 (issue #156), and the whole tree when `verify` is set.
#[allow(clippy::too_many_arguments)]
fn build_filestore_rename_job(
    crd_name: &str,
    ns: &str,
    image: &str,
    instance: &OdooInstance,
    refresh: &OdooStagingRefreshJob,
    target_conf: &str,
    source_db: &str,
    target_db: &str,
    verify_db: &str,
    filestore_pit: Option<&str>,
    verify: bool,
) -> Job {
    let mut envs = vec![
        env("SRC_DB", source_db),
        env("TGT_DB", target_db),
        env("FILESTORE", "/var/lib/odoo"),
        // Whether the script checks every cloned file against ir_attachment
        // before it renames anything, and chowns the whole tree after.  An
        // absent source tree is checked regardless: it is otherwise
        // indistinguishable from "this database has no attachments", and
        // guessing optimistically yields a green refresh with every
        // attachment silently missing.  The DB is the only authority.
        env("VERIFY_FILESTORE", if verify { "true" } else { "false" }),
        // `verify_db` is the DB the clone is in (the temp DB until the
        // cutover), not `target_db`, which still holds the old staging data.
        env("DB_NAME", verify_db),
        secret_env("HOST", target_conf, "db_host"),
        secret_env("PORT", target_conf, "db_port"),
        secret_env("USER", target_conf, "db_user"),
        secret_env("PASSWORD", target_conf, "db_password"),
    ];
    // Attachments written after the snapshot's point in time are legitimately
    // absent from it; without this every referenced file is required, which a
    // busy instance can never satisfy.  See `filestore_point_in_time`.
    if let Some(pit) = filestore_pit {
        envs.push(env("FILESTORE_PIT", pit));
    }
    let deadline = refresh
        .spec
        .active_deadline_seconds
        .unwrap_or(RENAME_JOB_DEADLINE_SECS);
    OdooJobBuilder::new(&format!("{crd_name}-fsrename-"), ns, refresh, instance)
        .active_deadline(deadline)
        // A PVC restored from a VolumeSnapshot can be Bound, mountable and
        // EMPTY: JuiceFS CSI reports ProvisioningSucceeded once the restore is
        // *scheduled*, then clones in a background Job (measured: ~11 min for a
        // 67k-file filestore, so ~25 min for 150k).  That Job rmdir()s the
        // target subPath first, so a pod which mounted beforehand is
        // bind-mounted to an unlinked inode and can NEVER observe the clone
        // landing -- waiting in-pod cannot work.  The only recovery is a new
        // pod with a new mount, which is precisely what backoffLimit yields.
        //
        // The retry COUNT must not be what gives up first: K8s backoff
        // (10 s doubling, capped at 6 min) means 8 retries wait only ~22 min,
        // less than a large populate.  Size the limit so the deadline binds.
        .backoff_limit(backoff_limit_outlasting(deadline))
        .containers(vec![Container {
            name: "rename-filestore".into(),
            image: Some(image.into()),
            command: Some(vec![
                "/bin/bash".into(),
                "-c".into(),
                with_filestore_verify_lib(RENAME_FILESTORE_SCRIPT),
            ]),
            env: Some(envs),
            volume_mounts: Some(odoo_volume_mounts()),
            security_context: Some(SecurityContext {
                run_as_user: Some(0),
                run_as_group: Some(0),
                ..Default::default()
            }),
            ..Default::default()
        }])
        .build()
}

/// The refresh's final Job, built once the DB clone and the filestore step
/// have succeeded: neutralize the clone, then cut it over into the live name.
///
/// - `temp_db` set (the clone is in the temp DB): the cutover
///   (`cutover-db.sh`) is the main container.  When `spec.neutralize` is
///   true, `neutralize.sh` runs against the temp DB as the init container,
///   so Kubernetes starts the cutover only after neutralize has verified,
///   and the cutover re-checks the neutralization flag itself.  With
///   neutralize disabled the cutover runs alone, so it still happens exactly
///   once.
/// - `temp_db` unset (a refresh an older operator started; its DB clone Job
///   already cut over): neutralize the live DB, no cutover.  With neutralize
///   disabled there is nothing left to do and this returns `None`.
///
/// One Job rather than a neutralize Job and a cutover Job keeps the status
/// roll-up at three sub-steps, and the spec-drift retry, which re-creates
/// this Job, re-runs both halves.
#[allow(clippy::too_many_arguments)]
fn build_final_job(
    crd_name: &str,
    ns: &str,
    image: &str,
    instance: &OdooInstance,
    refresh: &OdooStagingRefreshJob,
    target_conf: &str,
    target_db: &str,
    temp_db: Option<&str>,
    defaults: &crate::helpers::OperatorDefaults,
) -> Option<Job> {
    let pg_env = || {
        vec![
            secret_env("HOST", target_conf, "db_host"),
            secret_env("PORT", target_conf, "db_port"),
            secret_env("USER", target_conf, "db_user"),
            secret_env("PASSWORD", target_conf, "db_password"),
        ]
    };
    let neutralize = |db: &str| {
        let mut envs = vec![env("DB_NAME", db)];
        envs.extend(pg_env());
        envs.extend(staging_mail_env_vars(instance, defaults));
        // Neutralize runs the Odoo image; the db/filestore clone steps
        // (pg-client and rsync tooling) and the psql-only cutover
        // deliberately do not get the instance's extra env.
        apply_extra_env(
            Container {
                name: "neutralize".into(),
                image: Some(image.into()),
                command: Some(vec![
                    "/bin/bash".into(),
                    "-c".into(),
                    NEUTRALIZE_SCRIPT.into(),
                ]),
                env: Some(envs),
                volume_mounts: Some(odoo_volume_mounts()),
                ..Default::default()
            },
            instance,
        )
    };
    let (init_containers, main) = match (temp_db, refresh.spec.neutralize) {
        (Some(temp_db), neutralize_first) => {
            let mut envs = pg_env();
            envs.push(env("TEMP_DB", temp_db));
            envs.push(env("TGT_DB", target_db));
            if neutralize_first {
                envs.push(env("REQUIRE_NEUTRALIZED", "true"));
            }
            let cutover = Container {
                name: "cutover".into(),
                image: Some(image.into()),
                command: Some(vec![
                    "/bin/bash".into(),
                    "-c".into(),
                    CUTOVER_DB_SCRIPT.into(),
                ]),
                env: Some(envs),
                ..Default::default()
            };
            let inits = if neutralize_first {
                vec![neutralize(temp_db)]
            } else {
                vec![]
            };
            (inits, cutover)
        }
        (None, true) => (vec![], neutralize(target_db)),
        (None, false) => return None,
    };
    let prefix = if refresh.spec.neutralize {
        "neut"
    } else {
        "cutover"
    };
    Some(
        OdooJobBuilder::new(&format!("{crd_name}-{prefix}-"), ns, refresh, instance)
            // Neutralize is a small set of SQL UPDATEs (disable cron jobs,
            // swap ir_mail_server, blank API keys / passwords) and the cutover
            // a DROP + RENAME.  Realistic wall time is seconds; 5 min is
            // generous headroom for a slow DB.  The previous 30 min was
            // masking image-pull failures as long-running jobs instead of
            // failing fast — fixed in concert with the neutralize-image-hash
            // retry path so an image typo surfaces in 5 min instead of 30.
            .active_deadline(300)
            // Allow K8s' built-in exponential backoff to absorb transient pod
            // failures (script crashes, OOM, network blips during DB connect).
            // Both halves are safe to re-run: neutralize is idempotent, and a
            // cutover interrupted between its DROP and RENAME finishes on the
            // next attempt.  ImagePullBackOff is *not* covered by
            // backoffLimit (the Pod never exits) — that's the spec-drift
            // retry path's responsibility, gated on `neutralizeJobImageHash`.
            .backoff_limit(5)
            .init_containers(init_containers)
            .containers(vec![main])
            .build(),
    )
}

/// Spec-drift retry for the neutralize step.
///
/// When an OdooInstance is stuck in `InitFailed` because the staging refresh's
/// neutralize Job hit a terminal failure (typically `ImagePullBackOff` →
/// `DeadlineExceeded`), and the user has since corrected `spec.image`, this
/// detects the drift via the `neutralizeJobImageHash` recorded on the
/// failed refresh CR and resets it so the operator's normal recovery path
/// (`InitFailed → CloningFromSource`) can re-create the neutralize Job with
/// the corrected spec on the next reconcile tick.
///
/// Scope is intentionally narrow: only the neutralize sub-Job, only on a
/// hash mismatch.  DB and filestore failures rely on `backoffLimit` for
/// transient issues and require explicit user action otherwise.  This keeps
/// the retry loop bounded — repeated reconciles with the same broken image
/// don't churn (hash matches → nothing to do), only a real spec edit does.
///
/// Returns `true` if a reset was performed (caller may want to log).
pub(crate) async fn maybe_retry_failed_neutralize(
    instance: &OdooInstance,
    ctx: &Context,
) -> Result<bool> {
    let ns = instance.namespace().unwrap_or_default();
    let instance_name = instance.name_any();
    let image = instance
        .spec
        .image
        .as_deref()
        .unwrap_or(&ctx.defaults.odoo_image);
    let current_hash = neutralize_image_hash(image);

    let refreshes: Api<OdooStagingRefreshJob> = Api::namespaced(ctx.client.clone(), &ns);
    let list = refreshes.list(&kube::api::ListParams::default()).await?;

    // We only retry refresh jobs whose *neutralize* sub-step terminally
    // failed — that's the only failure mode where (a) the DB and filestore
    // work that preceded it is still good (so a retry doesn't redo the
    // expensive clone) and (b) a spec.image edit is the realistic
    // user-facing fix.  The aggregate `phase == Failed` is implied by the
    // rollup whenever any sub-job is Failed, so we don't need to gate on
    // it separately.
    //
    // Picking the most-recently-created candidate covers the case where
    // the user has historical Failed refresh CRs lying around from
    // previous attempts.
    let candidate = list
        .items
        .into_iter()
        .filter(|j| j.spec.odoo_instance_ref.name == instance_name)
        .filter(|j| {
            matches!(
                j.status
                    .as_ref()
                    .and_then(|s| s.neutralize_job_phase.as_ref()),
                Some(Phase::Failed)
            )
        })
        .max_by(|a, b| a.creation_timestamp().cmp(&b.creation_timestamp()));

    let Some(refresh) = candidate else {
        return Ok(false);
    };

    let recorded_hash = refresh
        .status
        .as_ref()
        .and_then(|s| s.neutralize_job_image_hash.as_deref());

    if recorded_hash == Some(current_hash.as_str()) {
        // Same image as the failed attempt — nothing changed, don't churn.
        return Ok(false);
    }

    let crd_name = refresh.name_any();
    let job_name = refresh
        .status
        .as_ref()
        .and_then(|s| s.neutralize_job_name.as_deref());

    // Best-effort cleanup of the underlying batch/v1 Job.  It's normally
    // already gone (TTL or DeadlineExceeded), so 404 is the expected case.
    if let Some(name) = job_name {
        let jobs_api: Api<Job> = Api::namespaced(ctx.client.clone(), &ns);
        match jobs_api.delete(name, &DeleteParams::background()).await {
            Ok(_) => {}
            Err(kube::Error::Api(ErrorResponse { code: 404, .. })) => {}
            Err(e) => return Err(Error::Kube(e)),
        }
    }

    // Clear the neutralize fields and reset the aggregate phase from
    // Failed back to Running.  The snapshot rollup will then re-classify
    // refresh_job as Active, the InitFailed → CloningFromSource transition
    // fires, and the regular ensure() path creates a fresh final Job
    // (neutralize, then cutover) from current spec.  The DB and filestore
    // steps stay completed — we don't redo them.  This works because a
    // failed final Job leaves the temp DB in place: neither neutralize.sh
    // nor cutover-db.sh drops it, and `drop_temp_db_of_failed_refresh`
    // skips a refresh whose final Job was created.
    patch_refresh_status(
        &ctx.client,
        &ns,
        &crd_name,
        &json!({
            "status": {
                "phase": Phase::Running,
                "neutralizeJobName": Option::<String>::None,
                "neutralizeJobPhase": Option::<Phase>::None,
                "neutralizeJobImageHash": Option::<String>::None,
                "message": "neutralize image changed; retrying with corrected spec",
            }
        }),
    )
    .await?;

    info!(
        crd_name = %crd_name,
        new_image = %image,
        new_hash = %current_hash,
        old_hash = ?recorded_hash,
        "neutralize spec-drift detected; cleared status to retry"
    );
    Ok(true)
}

/// Why a refresh's filestore step does not run, if it doesn't: a condition
/// reason and a human-readable explanation.  An ephemeral filestore on either
/// end skips it like `skipFilestore`: an emptyDir source has no PVC to
/// snapshot or copy from, and an emptyDir target has no PVC to copy into (its
/// filestore is declared regenerable, so there is nothing the clone would need
/// to carry over).
fn filestore_skip_reason(
    refresh: &OdooStagingRefreshJob,
    target: &OdooInstance,
    source: &OdooInstance,
) -> Option<(&'static str, String)> {
    if refresh.spec.skip_filestore {
        return Some(("SkipFilestore", "skipFilestore is set".into()));
    }
    match (is_ephemeral(source), is_ephemeral(target)) {
        (true, true) => Some((
            "SourceAndTargetEmptyDir",
            format!(
                "source {} and target {} both use an emptyDir filestore",
                source.name_any(),
                target.name_any()
            ),
        )),
        (true, false) => Some((
            "SourceEmptyDir",
            format!("source {} uses an emptyDir filestore", source.name_any()),
        )),
        (false, true) => Some((
            "TargetEmptyDir",
            format!("target {} uses an emptyDir filestore", target.name_any()),
        )),
        (false, false) => None,
    }
}

/// StorageClass annotation that turns on the per-file check of a cloned
/// filestore for every refresh onto that class.  It sits on the class because
/// the check works around its CSI driver, not around any one instance.
const VERIFY_FILESTORE_ANNOTATION: &str = "bemade.org/verify-cloned-filestore";

/// Whether this refresh checks every cloned file: `spec.verifyFilestore` when
/// set, otherwise the annotation on the target's StorageClass.  A class that
/// doesn't exist doesn't opt in; one that can't be read is an error, retried on
/// the next reconcile, rather than a check silently skipped.
async fn verify_cloned_filestore(
    client: &kube::Client,
    refresh: &OdooStagingRefreshJob,
    target: &OdooInstance,
) -> Result<bool> {
    if let Some(verify) = refresh.spec.verify_filestore {
        return Ok(verify);
    }
    let Some(class) = sc(target) else {
        return Ok(false);
    };
    let classes: Api<StorageClass> = Api::all(client.clone());
    Ok(classes
        .get_opt(class)
        .await?
        .is_some_and(|c| class_opts_into_verify(&c)))
}

fn class_opts_into_verify(class: &StorageClass) -> bool {
    class
        .metadata
        .annotations
        .as_ref()
        .and_then(|a| a.get(VERIFY_FILESTORE_ANNOTATION))
        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
}

fn can_refresh_with_snapshot(source_instance: &OdooInstance, dest_instance: &OdooInstance) -> bool {
    sc(source_instance).is_some() && sc(source_instance) == sc(dest_instance)
}

fn sc(instance: &OdooInstance) -> Option<&str> {
    instance
        .spec
        .filestore
        .as_ref()
        .and_then(|s| s.storage_class.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crd::odoo_instance::{CronSpec, IngressSpec, OdooInstanceSpec};
    use crate::crd::odoo_staging_refresh_job::{OdooStagingRefreshJobSpec, StagingSource};
    use crate::crd::shared::OdooInstanceRef;
    use kube::api::ObjectMeta;

    fn instance(name: &str) -> OdooInstance {
        OdooInstance {
            metadata: ObjectMeta {
                name: Some(name.into()),
                namespace: Some("ns".into()),
                uid: Some("inst-uid".into()),
                ..Default::default()
            },
            spec: OdooInstanceSpec {
                image: None,
                image_pull_secret: None,
                admin_password: "admin".into(),
                admin_password_secret_ref: None,
                replicas: 1,
                cron: CronSpec {
                    replicas: 1,
                    resources: None,
                },
                ingress: IngressSpec {
                    hosts: vec!["staging.example.com".into()],
                    issuer: None,
                    class: None,
                    gateway_ref: None,
                },
                resources: None,
                filestore: None,
                config_options: None,
                database: None,
                init: Default::default(),
                environment: Default::default(),
                production_instance_ref: None,
                strategy: None,
                webhook: None,
                probes: None,
                affinity: None,
                tolerations: vec![],
                read_only_sql_access: None,
                extra_env: vec![],
                extra_env_from: vec![],
            },
            status: None,
        }
    }

    fn refresh(name: &str) -> OdooStagingRefreshJob {
        OdooStagingRefreshJob {
            metadata: ObjectMeta {
                name: Some(name.into()),
                namespace: Some("ns".into()),
                uid: Some("refresh-uid".into()),
                ..Default::default()
            },
            spec: OdooStagingRefreshJobSpec {
                odoo_instance_ref: OdooInstanceRef {
                    name: "staging".into(),
                    namespace: None,
                },
                source: StagingSource {
                    instance_name: "prod".into(),
                    instance_namespace: None,
                },
                filestore_method: FilestoreMethod::Snapshot,
                skip_filestore: false,
                verify_filestore: None,
                neutralize: true,
                active_deadline_seconds: None,
                webhook: None,
            },
            status: None,
        }
    }

    /// The snapshot clone can hand back a root:root tree (JuiceFS CSI
    /// < v0.31.6 clones without -p) and kubelet never applies fsGroup on
    /// that RWX mount, so the rename container must run as root — as uid
    /// 100 its `mv` dies with EACCES (issue #156).
    #[test]
    fn rename_job_container_runs_as_root() {
        let inst = instance("staging");
        let job = build_filestore_rename_job(
            "refresh-x",
            "ns",
            "odoo:19",
            &inst,
            &refresh("refresh-x"),
            "staging-odoo-conf",
            "odoo_src",
            "odoo_tgt",
            "odoo_tgt_refresh_0123abcd",
            Some("2026-01-01T00:00:00Z"),
            true,
        );
        let pod = job.spec.unwrap().template.spec.unwrap();
        let container = &pod.containers[0];
        assert_eq!(container.name, "rename-filestore");
        assert_eq!(
            container
                .security_context
                .as_ref()
                .and_then(|sc| sc.run_as_user),
            Some(0),
            "rename container must override the pod's uid-100 security context"
        );
    }

    /// The rename script refuses to rename an unverified tree, and it verifies
    /// against `ir_attachment` — so without DB connection env vars it cannot
    /// run at all.  And because a pod that mounts mid-clone is pinned to the
    /// pre-clone inode, its only recovery is a *fresh pod*: with the builder's
    /// default backoffLimit of 0 the Job dies on the first attempt, every time,
    /// whenever it loses the race.  Both are wiring the script depends on and
    /// neither is visible from the script itself.
    #[test]
    fn rename_job_can_verify_and_retry() {
        let job = build_filestore_rename_job(
            "refresh-x",
            "ns",
            "odoo:19",
            &instance("staging"),
            &refresh("refresh-x"),
            "staging-odoo-conf",
            "odoo_src",
            "odoo_tgt",
            "odoo_tgt_refresh_0123abcd",
            Some("2026-01-01T00:00:00Z"),
            true,
        );
        let spec = job.spec.unwrap();
        assert!(
            spec.backoff_limit.unwrap_or(0) > 0,
            "rename Job must be retryable: a pod that mounted mid-clone can \
             never see the data, so only a new pod can succeed"
        );
        let envs = spec.template.spec.unwrap().containers[0]
            .env
            .clone()
            .unwrap_or_default();
        let names: Vec<&str> = envs.iter().map(|e| e.name.as_str()).collect();
        for required in [
            "SRC_DB",
            "TGT_DB",
            "DB_NAME",
            "HOST",
            "PORT",
            "USER",
            "PASSWORD",
            "FILESTORE_PIT",
        ] {
            assert!(
                names.contains(&required),
                "rename-filestore.sh requires ${required}; got {names:?}"
            );
        }
    }

    #[test]
    fn storage_class_opts_into_verify_by_annotation() {
        let class = |value: Option<&str>| StorageClass {
            metadata: ObjectMeta {
                annotations: value
                    .map(|v| [(VERIFY_FILESTORE_ANNOTATION.to_string(), v.to_string())].into()),
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(class_opts_into_verify(&class(Some("true"))));
        assert!(class_opts_into_verify(&class(Some("True"))));
        assert!(!class_opts_into_verify(&class(Some("false"))));
        assert!(!class_opts_into_verify(&class(Some(""))));
        assert!(!class_opts_into_verify(&class(None)));
    }

    /// The copy Job can verify its copy against `ir_attachment` before swapping
    /// it in, so it needs a DB connection, and the database it is handed is
    /// the one the copy is checked against.  The script must also find
    /// `verify_filestore` already defined in its command text.
    #[test]
    fn clone_job_can_verify_its_copy() {
        let job = build_filestore_clone_job(
            "refresh-x",
            "ns",
            "odoo:19",
            &instance("staging"),
            &refresh("refresh-x"),
            "prod-filestore-pvc",
            "odoo_src",
            "odoo_tgt",
            "staging-odoo-conf",
            "odoo_verify",
            true,
        );
        let container = &job.spec.unwrap().template.spec.unwrap().containers[0];
        let envs = container.env.clone().unwrap_or_default();
        let value = |name: &str| {
            envs.iter()
                .find(|e| e.name == name)
                .unwrap_or_else(|| panic!("clone-filestore.sh requires ${name}"))
        };
        assert_eq!(value("DB_NAME").value.as_deref(), Some("odoo_verify"));
        for name in ["HOST", "PORT", "USER", "PASSWORD"] {
            let sk = value(name)
                .value_from
                .as_ref()
                .and_then(|v| v.secret_key_ref.as_ref())
                .unwrap_or_else(|| panic!("${name} must come from the target conf Secret"));
            assert_eq!(sk.name, "staging-odoo-conf");
        }
        let text = container.command.as_ref().unwrap().last().unwrap();
        let defined = text
            .find("verify_filestore() {")
            .expect("verify_filestore defined");
        let script = text
            .find(CLONE_FILESTORE_SCRIPT)
            .expect("clone script present");
        assert!(
            defined < script,
            "verify_filestore must be defined before use"
        );
    }

    fn refresh_jobs(refresh: &OdooStagingRefreshJob) -> [Job; 3] {
        let inst = instance("staging");
        [
            build_db_clone_job(
                "refresh-x",
                "ns",
                "postgres:18-alpine",
                &inst,
                refresh,
                "prod-odoo-conf",
                "staging-odoo-conf",
                "odoo_src",
                "odoo_tgt",
                "odoo_tgt_refresh_0123abcd",
            ),
            build_filestore_clone_job(
                "refresh-x",
                "ns",
                "odoo:19",
                &inst,
                refresh,
                "prod-filestore-pvc",
                "odoo_src",
                "odoo_tgt",
                "staging-odoo-conf",
                "odoo_tgt",
                false,
            ),
            build_filestore_rename_job(
                "refresh-x",
                "ns",
                "odoo:19",
                &inst,
                refresh,
                "staging-odoo-conf",
                "odoo_src",
                "odoo_tgt",
                "odoo_tgt_refresh_0123abcd",
                None,
                false,
            ),
        ]
    }

    fn deadlines(jobs: &[Job]) -> Vec<Option<i64>> {
        jobs.iter()
            .map(|j| j.spec.as_ref().unwrap().active_deadline_seconds)
            .collect()
    }

    /// `spec.activeDeadlineSeconds` reaches every Job whose run time grows with
    /// the data, and leaving it unset keeps each Job's own default.
    #[test]
    fn refresh_deadline_override_applies_to_data_jobs() {
        let mut r = refresh("refresh-x");
        assert_eq!(
            deadlines(&refresh_jobs(&r)),
            [Some(3600), Some(7200), Some(7200)]
        );
        r.spec.active_deadline_seconds = Some(21_600);
        let jobs = refresh_jobs(&r);
        assert_eq!(deadlines(&jobs), [Some(21_600); 3]);

        // The rename Job waits out a snapshot populate by retrying, so a longer
        // deadline is worthless unless the retries last as long.
        let retries = jobs[2].spec.as_ref().unwrap().backoff_limit.unwrap();
        let waited: i64 = (0..retries).map(|n| (10_i64 << n.min(16)).min(360)).sum();
        assert!(
            waited >= 21_600,
            "{retries} retries only wait {waited}s of a 21600s deadline"
        );
    }

    /// An absurd deadline must not hang the reconciler counting retries.
    #[test]
    fn backoff_limit_is_bounded_for_huge_deadlines() {
        assert_eq!(backoff_limit_outlasting(i64::MAX), MAX_OUTLASTING_RETRIES);
    }

    /// The rename Job's retries exist to outwait an asynchronous CSI populate
    /// that scales with file count (~11 min for 67k files, so ~25 min for a
    /// 150k-file filestore).  Kubernetes delays retry n by 10 s * 2^(n-1),
    /// capped at 6 min, so a small backoffLimit runs out long before the
    /// deadline does: 8 retries is only ~22 min of waiting.  The deadline
    /// must be the binding limit, and it must cover a large populate.
    #[test]
    fn rename_job_retries_until_its_deadline() {
        let spec = build_filestore_rename_job(
            "refresh-x",
            "ns",
            "odoo:19",
            &instance("staging"),
            &refresh("refresh-x"),
            "staging-odoo-conf",
            "odoo_src",
            "odoo_tgt",
            "odoo_tgt_refresh_0123abcd",
            None,
            true,
        )
        .spec
        .unwrap();
        let deadline = spec
            .active_deadline_seconds
            .expect("rename Job has a deadline");
        let retries = spec.backoff_limit.unwrap_or(0);
        // kube-controller-manager's pod-failure backoff, independent of the code.
        let waited: i64 = (0..retries).map(|n| (10_i64 << n.min(16)).min(360)).sum();
        assert!(
            waited >= deadline,
            "{retries} retries wait only {waited}s, so they are exhausted before \
             the {deadline}s deadline: the deadline must be what stops the Job"
        );
        assert!(
            deadline >= 30 * 60,
            "a {deadline}s deadline does not cover a ~25 min populate"
        );
    }

    fn snapshot(requested: Option<&str>, taken: Option<&str>) -> VolumeSnapshot {
        use k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;
        use kube_custom_resources_rs::snapshot_storage_k8s_io::v1::volumesnapshots::VolumeSnapshotStatus;
        VolumeSnapshot {
            metadata: ObjectMeta {
                name: Some("refresh-x-src".into()),
                creation_timestamp: requested.map(|t| {
                    Time(
                        chrono::DateTime::parse_from_rfc3339(t)
                            .unwrap()
                            .with_timezone(&chrono::Utc),
                    )
                }),
                ..Default::default()
            },
            spec: VolumeSnapshotSpec {
                source: VolumeSnapshotSource {
                    persistent_volume_claim_name: Some("prod-filestore-pvc".into()),
                    volume_snapshot_content_name: None,
                },
                volume_snapshot_class_name: None,
            },
            status: Some(VolumeSnapshotStatus {
                creation_time: taken.map(str::to_string),
                ..Default::default()
            }),
        }
    }

    /// A driver may report `creationTime` at the end of a minutes-long tree
    /// walk; only files that existed when the snapshot was *requested* are
    /// guaranteed in the clone.  Whichever is earlier wins, in either order.
    #[test]
    fn point_in_time_is_the_earlier_snapshot_time() {
        let r = refresh("refresh-x");
        let walk_ends_late = snapshot(Some("2026-01-01T12:00:05Z"), Some("2026-01-01T12:07:30Z"));
        assert_eq!(
            filestore_point_in_time(Some(&walk_ends_late), &r).as_deref(),
            Some("2026-01-01T12:00:05Z")
        );
        let cut_reported_early =
            snapshot(Some("2026-01-01T12:00:05Z"), Some("2026-01-01T11:59:58Z"));
        assert_eq!(
            filestore_point_in_time(Some(&cut_reported_early), &r).as_deref(),
            Some("2026-01-01T11:59:58Z")
        );
    }

    /// The script compares against Odoo's naive-UTC timestamps, so a driver
    /// reporting a local offset must still reach it as UTC.
    #[test]
    fn point_in_time_is_rendered_in_utc() {
        let snap = snapshot(None, Some("2026-01-01T07:00:00-05:00"));
        assert_eq!(
            filestore_point_in_time(Some(&snap), &refresh("refresh-x")).as_deref(),
            Some("2026-01-01T12:00:00Z")
        );
    }

    /// An unreadable snapshot falls back to the refresh CR's creation time —
    /// always before the snapshot was requested, so still a safe bound —
    /// rather than to strict verification, which a busy instance never passes.
    #[test]
    fn point_in_time_falls_back_to_refresh_creation() {
        use k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;
        let mut r = refresh("refresh-x");
        r.metadata.creation_timestamp = Some(Time(
            chrono::DateTime::parse_from_rfc3339("2026-01-01T11:58:00Z")
                .unwrap()
                .with_timezone(&chrono::Utc),
        ));
        assert_eq!(
            filestore_point_in_time(None, &r).as_deref(),
            Some("2026-01-01T11:58:00Z")
        );
        let snap_without_times = snapshot(None, None);
        assert_eq!(
            filestore_point_in_time(Some(&snap_without_times), &r).as_deref(),
            Some("2026-01-01T11:58:00Z")
        );
    }

    /// The filestore scripts call `verify_filestore`, defined in a separate
    /// file they can only source from a checkout.  In a pod the definition
    /// must already be in the `bash -c` text, ahead of the script body, or
    /// every refresh fails on an undefined function.
    #[test]
    fn rename_job_command_defines_verify_before_the_script() {
        let job = build_filestore_rename_job(
            "refresh-x",
            "ns",
            "odoo:19",
            &instance("staging"),
            &refresh("refresh-x"),
            "staging-odoo-conf",
            "odoo_src",
            "odoo_tgt",
            "odoo_tgt_refresh_0123abcd",
            None,
            true,
        );
        let cmd = job.spec.unwrap().template.spec.unwrap().containers[0]
            .command
            .clone()
            .unwrap();
        let text = cmd.last().unwrap();
        let defined = text
            .find("verify_filestore() {")
            .expect("verify_filestore defined");
        let script = text
            .find(RENAME_FILESTORE_SCRIPT)
            .expect("rename script body present");
        assert!(
            defined < script,
            "verify_filestore must be defined before use"
        );
    }

    fn env_of(c: &Container, name: &str) -> Option<String> {
        c.env
            .as_ref()?
            .iter()
            .find(|e| e.name == name)
            .and_then(|e| e.value.clone())
    }

    fn final_job(neutralize: bool, temp_db: Option<&str>) -> Option<Job> {
        let mut r = refresh("refresh-x");
        r.spec.neutralize = neutralize;
        build_final_job(
            "refresh-x",
            "ns",
            "odoo:19",
            &instance("staging"),
            &r,
            "staging-odoo-conf",
            "odoo_tgt",
            temp_db,
            &crate::helpers::OperatorDefaults::default(),
        )
    }

    /// Issue #199: the live name only ever holds a neutralized database.
    /// With the clone in the temp DB, neutralize runs against the temp DB as
    /// the init container (so the cutover only starts once it has verified)
    /// and the cutover requires the neutralization flag.  With neutralize
    /// disabled the cutover still runs, alone.  A refresh an older operator
    /// started (clone already in the live DB) neutralizes the live DB and
    /// has nothing to cut over.
    #[test]
    fn final_job_neutralizes_the_clone_before_any_cutover() {
        let temp = "odoo_tgt_refresh_0123abcd";
        let pod = |j: Option<Job>| j.unwrap().spec.unwrap().template.spec.unwrap();

        let p = pod(final_job(true, Some(temp)));
        let inits = p.init_containers.unwrap_or_default();
        assert_eq!(inits.len(), 1);
        assert_eq!(inits[0].name, "neutralize");
        assert_eq!(env_of(&inits[0], "DB_NAME").as_deref(), Some(temp));
        assert_eq!(p.containers.len(), 1);
        let cut = &p.containers[0];
        assert_eq!(cut.name, "cutover");
        assert_eq!(env_of(cut, "TEMP_DB").as_deref(), Some(temp));
        assert_eq!(env_of(cut, "TGT_DB").as_deref(), Some("odoo_tgt"));
        assert_eq!(env_of(cut, "REQUIRE_NEUTRALIZED").as_deref(), Some("true"));

        let p = pod(final_job(false, Some(temp)));
        assert!(p.init_containers.unwrap_or_default().is_empty());
        assert_eq!(p.containers[0].name, "cutover");
        assert_eq!(env_of(&p.containers[0], "REQUIRE_NEUTRALIZED"), None);

        let p = pod(final_job(true, None));
        assert!(p.init_containers.unwrap_or_default().is_empty());
        assert_eq!(p.containers.len(), 1);
        assert_eq!(p.containers[0].name, "neutralize");
        assert_eq!(
            env_of(&p.containers[0], "DB_NAME").as_deref(),
            Some("odoo_tgt")
        );

        assert!(final_job(false, None).is_none());
    }

    /// The temp DB name must not change across the operator upgrade: a
    /// refresh in flight recomputes it (and `recreate_database` replaces a
    /// leftover of the same CR by that name).  Same formula as before the
    /// helper existed: `<live>_refresh_` + first 8 hex of sha256(CR UID).
    #[test]
    fn refresh_temp_db_name_is_stable_and_recognised() {
        let uid = "4f9c1e2a-0000-4000-8000-000000000001";
        let name = crate::helpers::refresh_temp_db_name("odoo_tgt", uid);
        assert_eq!(name, "odoo_tgt_refresh_5a2b05f4");
        assert!(crate::helpers::is_refresh_temp_db_name("odoo_tgt", &name));
        assert!(!crate::helpers::is_refresh_temp_db_name(
            "odoo_tgt", "odoo_tgt"
        ));
        assert!(!crate::helpers::is_refresh_temp_db_name(
            "odoo_tg",
            "odoo_tgt_refresh_5a2b05f4"
        ));
        assert!(!crate::helpers::is_refresh_temp_db_name(
            "odoo_tgt",
            "odoo_tgt_refresh_5A2B05F4"
        ));
    }
}
