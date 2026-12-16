#!/bin/bash
# Renames the filestore subdirectory on the staging instance's filestore PVC
# from the *source* database name to the *target* database name, after the
# snapshot-path refresh has cloned the source PVC verbatim.
#
# The snapshot path (CSI VolumeSnapshot → dataSourceRef) clones the source
# filestore PVC byte-for-byte, so the filestore lands under the *source* db
# name (e.g. filestore/odoo_<prod-uid>).  Odoo on staging looks under the
# *target* db name (filestore/odoo_<staging-uid>) and would otherwise find
# nothing — every attachment missing, web assets regenerated from scratch.
# This step reconciles the directory name so the cloned DB and filestore
# align.  The copy path (clone-filestore.sh) already maps SRC_DB → TGT_DB at
# copy time; this is its snapshot-path equivalent.
#
# ── Why this script verifies instead of trusting the mount ──────────────────
#
# A PVC provisioned from a VolumeSnapshot can be Bound, mountable and EMPTY.
# JuiceFS CSI returns ProvisioningSucceeded as soon as it has *scheduled* the
# restore, then performs the clone in a background Job that takes minutes
# (measured: ~11 min for a 67k-file filestore).  Worse, that Job rmdir()s the
# target subPath before cloning into it, so a pod that mounted beforehand is
# bind-mounted to an unlinked inode: it reports a healthy, writable, empty
# mount forever.  The poisoning is per-node and sticky, because JuiceFS shares
# one mount pod per (node, volume).
#
# Two consequences drive the logic below:
#
#   1. DO NOT WAIT IN-POD.  Polling for the tree to appear cannot work — this
#      pod's view will never change.  Fail fast instead and let the Job's
#      backoffLimit start a *new* pod, which gets a fresh mount.
#   2. NEVER ASSUME AN EMPTY FILESTORE IS CORRECT.  An absent source directory
#      is indistinguishable, from the filesystem alone, between "prod genuinely
#      has no attachments" and "the clone has not landed".  Guessing optimistically
#      yields a green refresh with every attachment silently missing.  The
#      database is the only authority: ir_attachment says what must be present.
#
# Verification runs BEFORE the rename, so an incomplete tree is never mutated.
#
# Checking every file is opt-in (VERIFY_FILESTORE), for storage whose driver
# behaves as above.  By default only an absent source tree is checked against
# the database: that catches the empty mount, not a partial clone.
#
# Runs as root.  The CSI snapshot clone can hand the whole tree back as
# root:root (JuiceFS CSI < v0.31.6 runs `juicefs clone` without -p), and
# kubelet never applies fsGroup on a JuiceFS RWX mount
# (fsGroupPolicy=ReadWriteOnceWithFSType), so as uid 100 the rename below
# dies with EACCES and Odoo could not write the tree afterwards either.
# Same trap restore-extract.sh documents; same remedy: chown at the end.  It
# is the same kind of driver flaw, so the recursive chown comes with
# VERIFY_FILESTORE too: on a driver that preserves ownership it rewrites every
# inode for nothing (19 of the 35 minutes of a 134k-file refresh).  By default
# only the folders this step relies on are handed over.
#
# Some attachments are legitimately absent: the snapshot is requested before
# the DB dump starts, so on a busy instance rows created in between reference
# files the snapshot never had.  FILESTORE_PIT (the snapshot's point in time)
# exempts those; see filestore-verify.sh for the rule and its safety margin.
#
# Required env vars:
#   SRC_DB, TGT_DB             — database names used as subdirectories under the PVC
#   FILESTORE                  — mount path of the filestore PVC (e.g. /var/lib/odoo)
#   HOST, PORT, USER, PASSWORD — PostgreSQL connection for the verification query
#   DB_NAME                    — target database, authority for what must be present
# Optional:
#   FILESTORE_PIT   — RFC 3339 UTC point in time of the source snapshot; without
#                     it every referenced file is required
#   FILESTORE_OWNER — uid:gid to hand the tree to (default 100:101, odoo)
#   VERIFY_FILESTORE — "true" to check every attachment before the rename and
#                     reset the owner of the whole tree after it

set -euo pipefail

# verify_filestore comes from filestore-verify.sh.  In a Job pod the operator
# prepends that file to this script, so it is already defined; run from a
# checkout, source it from alongside this script.
if ! declare -F verify_filestore >/dev/null; then
    # shellcheck source=filestore-verify.sh
    . "$(dirname "${BASH_SOURCE[0]}")/filestore-verify.sh"
fi

MOUNT="${FILESTORE:-/var/lib/odoo}"
FS="${MOUNT}/filestore"
OWNER="${FILESTORE_OWNER:-100:101}"
VERIFY="${VERIFY_FILESTORE:-false}"
SRC_DIR="${FS}/${SRC_DB}"
TGT_DIR="${FS}/${TGT_DB}"

# The mount root always goes to the odoo uid, not just filestore/<tgt>: Odoo
# lazily mkdirs sessions/ there on first request, and a root-owned,
# non-world-writable root is the health-500 in #156.
finish() {
    if [ "$VERIFY" = true ]; then
        chown -R "$OWNER" "$MOUNT"
    else
        chown "$OWNER" "$MOUNT" "$FS" "$TGT_DIR"
    fi
    echo "=== Filestore rename complete (owner $OWNER) ==="
}

not_landed() {
    echo "The snapshot clone has almost certainly not finished. This pod cannot" >&2
    echo "observe it finishing -- its mount is pinned to the pre-clone inode --" >&2
    echo "so failing now so a fresh pod retries against a fresh mount." >&2
    exit 1
}

echo "=== Rename filestore: $SRC_DIR -> $TGT_DIR (check every file: $VERIFY) ==="

# With identical db names (e.g. spec.database.name pinned to the same value on
# both instances) SRC_DIR is TGT_DIR, so the first branch covers that too.
if [ -d "$SRC_DIR" ]; then
    VERIFY_DIR="$SRC_DIR"
elif [ -d "$TGT_DIR" ]; then
    # An earlier attempt of this Job already renamed the tree.
    echo "Source absent, target present — already renamed by an earlier attempt"
    VERIFY_DIR="$TGT_DIR"
else
    # Neither exists.  That is correct ONLY if the database requires no
    # file at all; verifying the absent tree says exactly that.  Otherwise
    # it is a mount the clone has not landed on, and creating an empty
    # target would make the refresh look complete.
    echo "Neither $SRC_DIR nor $TGT_DIR exists"
    verify_filestore "$SRC_DIR" || not_landed
    echo "No filestore present and none required — nothing to do"
    mkdir -p "$TGT_DIR"
    finish
    exit 0
fi

# Verify BEFORE mutating, so a partially-populated tree is never renamed.
if [ "$VERIFY" = true ]; then
    verify_filestore "$VERIFY_DIR" || not_landed
fi

# With identical db names the tree is already in place, and merging a
# directory into itself would fail.
if [ "$SRC_DIR" = "$TGT_DIR" ]; then
    echo "Source and target db names identical — nothing to rename"
elif [ "$VERIFY_DIR" = "$SRC_DIR" ]; then
    if [ ! -e "$TGT_DIR" ]; then
        # Fast path: atomic rename within the same filesystem.
        mv "$SRC_DIR" "$TGT_DIR"
    else
        # Target already exists (e.g. Odoo regenerated a few asset bundles
        # against the staging db before the rename).  Merge source into target
        # — filestore entries are content-addressable (sha1 filenames), so any
        # name collision refers to identical content by construction — then drop
        # the now-redundant source dir.  shutil.copytree(dirs_exist_ok=True)
        # matches the rsync -a semantics used elsewhere; rsync isn't in the odoo
        # image.
        python3 -c "
import shutil, sys
shutil.copytree(sys.argv[1], sys.argv[2], dirs_exist_ok=True)
" "$SRC_DIR" "$TGT_DIR"
        rm -rf "$SRC_DIR"
        # copytree ran as root, so what it copied belongs to root.
        chown -R "$OWNER" "$TGT_DIR"
    fi
fi

finish
