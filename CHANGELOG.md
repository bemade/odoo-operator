# Changelog

## [2.11.0](https://github.com/bemade/odoo-operator/compare/v2.10.0...v2.11.0) (2026-12-17)


### Features

* **jobs:** make the Job deadline configurable per job CR ([#226](https://github.com/bemade/odoo-operator/issues/226)) ([6ebcf87](https://github.com/bemade/odoo-operator/commit/6ebcf87cf297afb3f70348b5351148fe88fbb2d6)), closes [#171](https://github.com/bemade/odoo-operator/issues/171)

## [2.10.0](https://github.com/bemade/odoo-operator/compare/v2.9.1...v2.10.0) (2026-12-16)


### Features

* **refresh:** make the cloned filestore check opt-in ([#223](https://github.com/bemade/odoo-operator/issues/223)) ([390dcdb](https://github.com/bemade/odoo-operator/commit/390dcdbfb5fad6338b3b0f021991f712f3e2ceeb))

## [2.9.1](https://github.com/bemade/odoo-operator/compare/v2.9.0...v2.9.1) (2026-11-05)


### Bug Fixes

* **filestore:** propagate host mount changes into web and cron pods ([#221](https://github.com/bemade/odoo-operator/issues/221)) ([82b6a50](https://github.com/bemade/odoo-operator/commit/82b6a50acd69e1002c578bdaa4f1461c0d7024ad)), closes [#220](https://github.com/bemade/odoo-operator/issues/220)

## [2.9.0](https://github.com/bemade/odoo-operator/compare/v2.8.5...v2.9.0) (2026-11-02)


### Features

* **security:** add spec.adminPasswordSecretRef and deprecate spec.adminPassword ([#211](https://github.com/bemade/odoo-operator/issues/211)) ([11e2bc6](https://github.com/bemade/odoo-operator/commit/11e2bc61a974e7ed43a60652c1ac5b0233f7647e))


### Bug Fixes

* **chart:** run the operator as a singleton and shut down gracefully ([#206](https://github.com/bemade/odoo-operator/issues/206)) ([1ac3dd3](https://github.com/bemade/odoo-operator/commit/1ac3dd3ed6c21a52836e6f37b1b23f0ad51ee6e2))
* **postgres:** only reset a role's password on an authentication failure ([#207](https://github.com/bemade/odoo-operator/issues/207)) ([58b55af](https://github.com/bemade/odoo-operator/commit/58b55af03d2aaf02cc9586bdbb0385de0e0cb096))
* **security:** render odoo.conf into a Secret instead of a ConfigMap ([#210](https://github.com/bemade/odoo-operator/issues/210)) ([11e2bc6](https://github.com/bemade/odoo-operator/commit/11e2bc61a974e7ed43a60652c1ac5b0233f7647e))
* **staging-refresh:** make the filestore step verifiable and recoverable ([#209](https://github.com/bemade/odoo-operator/issues/209)) ([11e2bc6](https://github.com/bemade/odoo-operator/commit/11e2bc61a974e7ed43a60652c1ac5b0233f7647e))
* **staging-refresh:** neutralize the temp DB before the cutover ([#208](https://github.com/bemade/odoo-operator/issues/208)) ([518e2b6](https://github.com/bemade/odoo-operator/commit/518e2b68762392ae41bda51646ee3c68e6a4e5fc)), closes [#199](https://github.com/bemade/odoo-operator/issues/199)

## [2.8.5](https://github.com/bemade/odoo-operator/compare/v2.8.4...v2.8.5) (2026-10-27)


### Bug Fixes

* **staging-refresh:** record the ephemeral filestore skip so the refresh completes ([#202](https://github.com/bemade/odoo-operator/issues/202)) ([289b687](https://github.com/bemade/odoo-operator/commit/289b6879d801b5633f8851286357844ab7df224c)), closes [#201](https://github.com/bemade/odoo-operator/issues/201)

## [2.8.4](https://github.com/bemade/odoo-operator/compare/v2.8.3...v2.8.4) (2026-10-02)


### Bug Fixes

* **filestore:** create a staging PVC empty on snapshot-only CSI drivers ([#198](https://github.com/bemade/odoo-operator/issues/198)) ([1d22a03](https://github.com/bemade/odoo-operator/commit/1d22a03be64d0fd0177cd56bc0534afc39cfc7ed)), closes [#195](https://github.com/bemade/odoo-operator/issues/195)

## [2.8.3](https://github.com/bemade/odoo-operator/compare/v2.8.2...v2.8.3) (2026-10-02)


### Bug Fixes

* **staging-refresh:** leave unaccent to the dump when the source provides it its own way ([#196](https://github.com/bemade/odoo-operator/issues/196)) ([e6040a1](https://github.com/bemade/odoo-operator/commit/e6040a13cd078f8714b6276e4cc563abb132a1df))

## [2.8.2](https://github.com/bemade/odoo-operator/compare/v2.8.1...v2.8.2) (2026-09-29)


### Bug Fixes

* **staging-refresh:** prepare the clone temp DB with an indexable unaccent ([#192](https://github.com/bemade/odoo-operator/issues/192)) ([0d3cde0](https://github.com/bemade/odoo-operator/commit/0d3cde07930681436273b25e462ac47191c3838c)), closes [#191](https://github.com/bemade/odoo-operator/issues/191)

## [2.8.1](https://github.com/bemade/odoo-operator/compare/v2.8.0...v2.8.1) (2026-09-25)


### Bug Fixes

* **backup:** upload and download with rclone instead of minio/mc ([#189](https://github.com/bemade/odoo-operator/issues/189)) ([0d088e8](https://github.com/bemade/odoo-operator/commit/0d088e80dfefbe675ebfbb9ccdd10692a0fc098d))

## [2.8.0](https://github.com/bemade/odoo-operator/compare/v2.7.3...v2.8.0) (2026-09-25)


### Features

* optional ephemeral (emptyDir) filestore ([#170](https://github.com/bemade/odoo-operator/issues/170)) ([a4953b0](https://github.com/bemade/odoo-operator/commit/a4953b09d92baba960ec84ea34832ddbc55569f5))


### Bug Fixes

* **refresh:** let sub-Job backoff run before declaring the refresh failed ([#186](https://github.com/bemade/odoo-operator/issues/186)) ([2873f1b](https://github.com/bemade/odoo-operator/commit/2873f1b8c6b2fb4ffee97f7b3020a6efdc68e389))
* **refresh:** repair rename-filestore script test and same-name rename ([#187](https://github.com/bemade/odoo-operator/issues/187)) ([861f085](https://github.com/bemade/odoo-operator/commit/861f085d237172049d4fda4ef2c765400bfbb304))

## [2.7.3](https://github.com/bemade/odoo-operator/compare/v2.7.2...v2.7.3) (2026-09-22)


### Bug Fixes

* **refresh:** verify the cloned filestore before renaming it ([#183](https://github.com/bemade/odoo-operator/issues/183)) ([96297e9](https://github.com/bemade/odoo-operator/commit/96297e96a6bd34237082f6545bdddabe0b1b4e71))

## [2.7.2](https://github.com/bemade/odoo-operator/compare/v2.7.1...v2.7.2) (2026-09-22)


### Bug Fixes

* **refresh:** run the snapshot-path rename Job as root and chown the mount ([#181](https://github.com/bemade/odoo-operator/issues/181)) ([b2be868](https://github.com/bemade/odoo-operator/commit/b2be86803adecb140d8f37fd7e3ab4a8b0ac8ac8)), closes [#156](https://github.com/bemade/odoo-operator/issues/156)

## [2.7.1](https://github.com/bemade/odoo-operator/compare/v2.7.0...v2.7.1) (2026-09-04)


### Bug Fixes

* **database-migration:** stop the migration racing the instance's own pods ([#175](https://github.com/bemade/odoo-operator/issues/175)) ([19958b8](https://github.com/bemade/odoo-operator/commit/19958b81ad19350c35357ea02f95fd27077222ad)), closes [#172](https://github.com/bemade/odoo-operator/issues/172)

## [2.7.0](https://github.com/bemade/odoo-operator/compare/v2.6.0...v2.7.0) (2026-09-03)


### Features

* **webhook:** re-issue the serving certificate when it no longer chains to the CA ([4c01553](https://github.com/bemade/odoo-operator/commit/4c01553efc7a42a617c263782f2eb48a5a1a0bcf))


### Bug Fixes

* **jobs:** stop credentials reaching job logs and job manifests ([0846721](https://github.com/bemade/odoo-operator/commit/0846721ce7867ec6eeff0e89972c497406566488))
* **webhook:** stop the CA and its leaf certificate renewing in lockstep ([8add085](https://github.com/bemade/odoo-operator/commit/8add085a5db8f8ee0d4d45d8832194eaae4c4557))

## [2.6.0](https://github.com/bemade/odoo-operator/compare/v2.5.0...v2.6.0) (2026-08-14)


### Features

* **crd:** make unaccent opt-out via spec.database.unaccent ([2e77bb9](https://github.com/bemade/odoo-operator/commit/2e77bb9e3439e92cd1a566f321583af104a697cb))
* **postgres:** ensure pg_trgm and unaccent exist in tenant databases ([aa65c2d](https://github.com/bemade/odoo-operator/commit/aa65c2d188ef3d489b58a9f1f47850771161bb41))

## [2.5.0](https://github.com/bemade/odoo-operator/compare/v2.4.2...v2.5.0) (2026-07-09)


### Features

* **gc:** garbage-collect finished job CRs to bound reconcile cost ([8c8f121](https://github.com/bemade/odoo-operator/commit/8c8f121c8f1a24b42dcb29ce6989e5cb0d9489c7))
* **scaling:** expose the pod selector via the scale subresource ([abbb5dd](https://github.com/bemade/odoo-operator/commit/abbb5ddebe7a46fc0646f3044e7dc76279278c70))


### Bug Fixes

* **refresh:** rename filestore to target db name on snapshot path ([e21d562](https://github.com/bemade/odoo-operator/commit/e21d562780890308d4e1dcae61b60a6527772c3f))


### Performance Improvements

* **reconcile:** server-side filter job-CR lists via selectableFields ([da92c38](https://github.com/bemade/odoo-operator/commit/da92c388e894ef7fa08e7beafed9bbde98a2493d))

## [2.4.2](https://github.com/bemade/odoo-operator/compare/v2.4.1...v2.4.2) (2026-07-03)


### Bug Fixes

* **backup:** allow backups while the instance is Stopped ([#151](https://github.com/bemade/odoo-operator/issues/151)) ([2107cd1](https://github.com/bemade/odoo-operator/commit/2107cd12c453cf5cf73d7010663b57c15ab9785d))
* **cleanup:** scale deployments down before dropping database ([#153](https://github.com/bemade/odoo-operator/issues/153)) ([#154](https://github.com/bemade/odoo-operator/issues/154)) ([d711322](https://github.com/bemade/odoo-operator/commit/d711322eda477409102c727f5156e0a0a105781b))

## [2.4.1](https://github.com/bemade/odoo-operator/compare/v2.4.0...v2.4.1) (2026-06-26)


### Bug Fixes

* **restore:** strip COMMENT ON EXTENSION from plain SQL load ([#149](https://github.com/bemade/odoo-operator/issues/149)) ([ac6be2a](https://github.com/bemade/odoo-operator/commit/ac6be2a28a33cc20bc0061db2ab3ae63dadb2ce2))

## [2.4.0](https://github.com/bemade/odoo-operator/compare/v2.3.0...v2.4.0) (2026-06-15)


### Features

* inject spec.extraEnv / spec.extraEnvFrom into instance Odoo containers ([#127](https://github.com/bemade/odoo-operator/issues/127)) ([541b769](https://github.com/bemade/odoo-operator/commit/541b769a2841cf54b57392887d5b86f0e0b4de15))


### Bug Fixes

* **ci:** sanitize workflow_dispatch tag input in release workflow ([#136](https://github.com/bemade/odoo-operator/issues/136)) ([#142](https://github.com/bemade/odoo-operator/issues/142)) ([de9dd89](https://github.com/bemade/odoo-operator/commit/de9dd89d4fa91d40f1e39f61202e3b2b9f878c7a))
* **webhook:** hot-reload TLS serving cert on rotation ([#143](https://github.com/bemade/odoo-operator/issues/143)) ([59d1f73](https://github.com/bemade/odoo-operator/commit/59d1f73516c54cfe667f424ebcf441d6e3d8d69d))

## [2.3.0](https://github.com/bemade/odoo-operator/compare/v2.2.0...v2.3.0) (2026-06-12)


### Features

* **operator:** inject RO DB creds into web pod when readOnlySqlAccess enabled ([#139](https://github.com/bemade/odoo-operator/issues/139)) ([f5f27f5](https://github.com/bemade/odoo-operator/commit/f5f27f5b378479a396d34005bda6551ef24908c1))

## [2.2.0](https://github.com/bemade/odoo-operator/compare/v2.1.0...v2.2.0) (2026-06-11)


### Features

* opt-in per-tenant read-only SQL access role ([#3731](https://github.com/bemade/odoo-operator/issues/3731)) ([#135](https://github.com/bemade/odoo-operator/issues/135)) ([226568f](https://github.com/bemade/odoo-operator/commit/226568f8231ea6bb6408a67610a69b018d173afd))


### Bug Fixes

* **postgres:** only ALTER ROLE when the supplied password does not already authenticate ([#134](https://github.com/bemade/odoo-operator/issues/134)) ([45bd6f7](https://github.com/bemade/odoo-operator/commit/45bd6f74581ccc150d71c16fc1d8641f63846acd)), closes [#128](https://github.com/bemade/odoo-operator/issues/128)
* probe the Odoo version on the demo init path so --with-demo isn't sent to Odoo &lt;=18 ([#133](https://github.com/bemade/odoo-operator/issues/133)) ([bde4355](https://github.com/bemade/odoo-operator/commit/bde435593c428c793ea377b803cc6139ffe40304)), closes [#130](https://github.com/bemade/odoo-operator/issues/130)

## [2.1.0](https://github.com/bemade/odoo-operator/compare/v2.0.0...v2.1.0) (2026-05-29)


### Features

* **database:** missingPolicy for auto-recovery when DB is dropped out-of-band ([#124](https://github.com/bemade/odoo-operator/issues/124)) ([8ffa04e](https://github.com/bemade/odoo-operator/commit/8ffa04e149623787e0a724af519ab41b6440a4c8))


### Bug Fixes

* **finalizer:** retain postgres-cleanup finalizer when delete_role fails ([#121](https://github.com/bemade/odoo-operator/issues/121)) ([15fcf42](https://github.com/bemade/odoo-operator/commit/15fcf42f5af058d814fedaa5ae709d9c5e74c3fe))
* **postgres:** reset role password on every ensure_role; surface real PG error ([#123](https://github.com/bemade/odoo-operator/issues/123)) ([c7f1341](https://github.com/bemade/odoo-operator/commit/c7f13411bfca18e4c9ecafa656b0307ba6e0e1fe))

## [2.0.0](https://github.com/bemade/odoo-operator/compare/v1.13.0...v2.0.0) (2026-05-28)


### ⚠ BREAKING CHANGES

* **chart:** For clusters already running the chart, the first `helm upgrade` after this release may report an ownership conflict. In such a case, the secret must either be relabeled or recreated so that Helm can adopt it.

### Features

* **ci:** publish multi-arch images via native build matrix ([ed93ac2](https://github.com/bemade/odoo-operator/commit/ed93ac22585fcf5f6ff5900eb3867c9426ba2dea))


### Bug Fixes

* **chart:** make imagePullSecrets a release-managed resource ([ea3e351](https://github.com/bemade/odoo-operator/commit/ea3e3514415d58825e5b6ffa6f6c31974a41af2e)), closes [#117](https://github.com/bemade/odoo-operator/issues/117)
* **rbac:** grant operator VolumeSnapshot create/delete ([c03e9c8](https://github.com/bemade/odoo-operator/commit/c03e9c89c278fb0f3fe50d30c6d0fdd3e0eb4de0))
* **refresh:** always create-or-adopt source snapshot ([2c011e8](https://github.com/bemade/odoo-operator/commit/2c011e855f14541668542ef0e1793967f7ac4277))
* **restore:** chown filestore to odoo uid after zip extract ([e8ed70c](https://github.com/bemade/odoo-operator/commit/e8ed70cac19b5d88275c4aef0a77d88ecda2b163))

## [1.13.0](https://github.com/bemade/odoo-operator/compare/v1.12.2...v1.13.0) (2026-05-08)


### Features

* **refresh:** use VolumeSnapshot intermediary for filestore clone ([471fefa](https://github.com/bemade/odoo-operator/commit/471fefa87273aefc9de1e47648e9bb7e3c564648))
* **refresh:** use VolumeSnapshot intermediary for filestore clone ([fde1bfc](https://github.com/bemade/odoo-operator/commit/fde1bfc6a16a03642998d758d844b72216c2dede))


### Bug Fixes

* bump filestore-migration deadline to 2h, drop neutralize to 5m ([9f525a7](https://github.com/bemade/odoo-operator/commit/9f525a718ef40d68ac0abcd1535f8ed805d3af97))
* bump filestore-migration deadline to 2h, drop neutralize to 5m ([77ff741](https://github.com/bemade/odoo-operator/commit/77ff7414ed952465b3e19d2fe324b477df6f2dcf))

## [1.12.2](https://github.com/bemade/odoo-operator/compare/v1.12.1...v1.12.2) (2026-05-08)


### Bug Fixes

* **refresh:** retry neutralize on image change; bump backoffLimit ([8763092](https://github.com/bemade/odoo-operator/commit/8763092016d95816795f3d5f87d714f95746349c))
* **refresh:** retry neutralize on image change; bump backoffLimit ([efea992](https://github.com/bemade/odoo-operator/commit/efea9920fb8dc3054fe8394e3822d263573775a0))
* **refresh:** tighten neutralize-retry filter; use defaults.odoo_image ([9833bd6](https://github.com/bemade/odoo-operator/commit/9833bd666fb3e299f487d457a9f2735e27a6e481))

## [1.12.1](https://github.com/bemade/odoo-operator/compare/v1.12.0...v1.12.1) (2026-05-08)


### Bug Fixes

* **snapshot:** skip filestore PVC reconcile during CloningFromSource ([fdc2675](https://github.com/bemade/odoo-operator/commit/fdc2675160d782596ea8e5940178d346d3353936))
* **snapshot:** skip filestore PVC reconcile during CloningFromSource ([ff80b5a](https://github.com/bemade/odoo-operator/commit/ff80b5a603a2245775432647acbe57a6c2142a9f))

## [1.12.0](https://github.com/bemade/odoo-operator/compare/v1.11.0...v1.12.0) (2026-05-07)


### Features

* **refresh:** snapshot/clone mode for staging filestore copy ([a25f448](https://github.com/bemade/odoo-operator/commit/a25f4487f3b1e7c0bab7fa822562c2f2e4b582a7))
* **refresh:** snapshot/clone mode for staging filestore copy ([04aeb81](https://github.com/bemade/odoo-operator/commit/04aeb81785113b3e31c5babd3319ae0a8305965d))


### Bug Fixes

* **snapshot:** drop dataSourceRef.namespace for same-namespace clones ([826ba2a](https://github.com/bemade/odoo-operator/commit/826ba2a53c99fc85d903fb0d3211e881a8d3dd10))

## [1.11.0](https://github.com/bemade/odoo-operator/compare/v1.10.6...v1.11.0) (2026-05-04)


### Features

* **operator:** wire defaults.resources/affinity/tolerations to Odoo pods ([74d5dcf](https://github.com/bemade/odoo-operator/commit/74d5dcfc2ee863ad58c1b347f6be6cffd6dcfd4e))
* **operator:** wire defaults.resources/affinity/tolerations to Odoo pods ([218b53b](https://github.com/bemade/odoo-operator/commit/218b53b650c8bfce74bba838985d2c17d685ba27))

## [1.10.6](https://github.com/bemade/odoo-operator/compare/v1.10.5...v1.10.6) (2026-05-04)


### Bug Fixes

* **filestore:** reconcile PVC storage size on spec changes ([e484de0](https://github.com/bemade/odoo-operator/commit/e484de036c3a50bd013e973dbf37933947a75d21))
* **filestore:** reconcile PVC storage size on spec changes ([12114a9](https://github.com/bemade/odoo-operator/commit/12114a9c4c0f91561e772e13b7aefa9980eff66a))

## [1.10.5](https://github.com/bemade/odoo-operator/compare/v1.10.4...v1.10.5) (2026-05-04)


### Bug Fixes

* **backup:** split package and upload to drop apk dependency ([a2291f9](https://github.com/bemade/odoo-operator/commit/a2291f9cf25dabe6d36789e561ea6d9496499d31))

## [1.10.4](https://github.com/bemade/odoo-operator/compare/v1.10.3...v1.10.4) (2026-05-02)


### Bug Fixes

* **backup,restore:** trigger release for PG18 client/server fix ([b3e5974](https://github.com/bemade/odoo-operator/commit/b3e5974c876f6003b642b3e4f7357eebfae6da6a))
* **backup,restore:** trigger release for PG18 client/server fix ([8ad924f](https://github.com/bemade/odoo-operator/commit/8ad924f80fa0a56d10bcadab30694119f9b36bb5))

## [1.10.3](https://github.com/bemade/odoo-operator/compare/v1.10.2...v1.10.3) (2026-05-02)


### Bug Fixes

* **db-migration:** use pg-tools image matching server major version ([9674175](https://github.com/bemade/odoo-operator/commit/9674175d64762e593b6b572e88dfc334cc8f9a53))
* **db-migration:** use pg-tools image matching server major version ([aa02c4d](https://github.com/bemade/odoo-operator/commit/aa02c4d5e6fc3e82d8c097f3c6dd4a1cfd08dd1e))
* **staging-refresh:** use pg-tools image matching server major version ([d6769a3](https://github.com/bemade/odoo-operator/commit/d6769a3bfdc908854ac0b45eabbc628840039af7))

## [1.10.2](https://github.com/bemade/odoo-operator/compare/v1.10.1...v1.10.2) (2026-04-27)


### Bug Fixes

* **staging-refresh:** record sub-job phases to survive Job GC ([92482ba](https://github.com/bemade/odoo-operator/commit/92482ba102d0d4eea92b8a97790f49614d347d75))

## [1.10.1](https://github.com/bemade/odoo-operator/compare/v1.10.0...v1.10.1) (2026-04-23)


### Bug Fixes

* **scripts:** strip COMMENT ON EXTENSION from pg_dump stream ([5c21fdb](https://github.com/bemade/odoo-operator/commit/5c21fdb878dae07e6bbb1ecc2eddd567cbddb4c8))
* **scripts:** strip COMMENT ON EXTENSION from pg_dump stream ([cc194c7](https://github.com/bemade/odoo-operator/commit/cc194c7db4f839d875de2b4f21ef6c4441d98288))

## [1.10.0](https://github.com/bemade/odoo-operator/compare/v1.9.0...v1.10.0) (2026-04-23)


### Features

* **instance:** productionInstanceRef auto-clones staging from prod ([760ef55](https://github.com/bemade/odoo-operator/commit/760ef554e0b3dfa0f7ec24e23e773277e60ca0d6))
* **instance:** productionInstanceRef auto-clones staging from prod ([9b6687b](https://github.com/bemade/odoo-operator/commit/9b6687b0b414f02973b44d23a9968a03e08351c2))

## [1.9.0](https://github.com/bemade/odoo-operator/compare/v1.8.0...v1.9.0) (2026-04-22)


### Features

* **mail:** staging instances auto-redirect SMTP to Mailpit (BREAKING) ([aedf19c](https://github.com/bemade/odoo-operator/commit/aedf19c1abfc132263e8be634b8d0a58f8ae15d8))
* **mail:** staging instances auto-redirect SMTP to Mailpit (BREAKING) ([9186467](https://github.com/bemade/odoo-operator/commit/9186467e068c7ead1ba32ede06cce7df32e8236b))

## [1.8.0](https://github.com/bemade/odoo-operator/compare/v1.7.0...v1.8.0) (2026-04-22)


### Features

* **instance:** environment label (Staging default) for Calico policies ([1b89d4f](https://github.com/bemade/odoo-operator/commit/1b89d4f9b583db90388a29e19b76fe3b6ef3b7b0))
* **instance:** environment label (Staging default) for Calico policies ([5bbc226](https://github.com/bemade/odoo-operator/commit/5bbc226d0d7d885621a0c061a1ecb79a76c42144))
* **staging:** Phase 1 — OdooStagingRefreshJob + cloning pipeline ([dd0eb9d](https://github.com/bemade/odoo-operator/commit/dd0eb9da82134bf12065699683052ca1e3a8132f))
* **staging:** Phase 1 — OdooStagingRefreshJob CRD + cloning pipeline ([9e902df](https://github.com/bemade/odoo-operator/commit/9e902df51d9abd81be224f96c0ca772e07e5f2b6))


### Bug Fixes

* **restore:** harden pipeline against un-neutralized DB incidents ([d112c7e](https://github.com/bemade/odoo-operator/commit/d112c7e5b4388fcfb7285a5299371683f8607df7))
* **restore:** harden pipeline against un-neutralized DB incidents ([d112c7e](https://github.com/bemade/odoo-operator/commit/d112c7e5b4388fcfb7285a5299371683f8607df7))
* **restore:** harden pipeline against un-neutralized DB incidents ([c3b04d8](https://github.com/bemade/odoo-operator/commit/c3b04d804a6662a7e820830b30fb8b90715d1d36))
* **staging:** live-test fixes for the clone pipeline ([9cffed3](https://github.com/bemade/odoo-operator/commit/9cffed33e04d655a497246f9e6af40b6f57cfda3))
* **starting:** detect and recover from stuck volume mounts ([8a60680](https://github.com/bemade/odoo-operator/commit/8a60680826e6fac16dd525db7770257b44de3670))
* **starting:** detect and recover from stuck volume mounts ([aca4b7e](https://github.com/bemade/odoo-operator/commit/aca4b7e50803b77a1a0e5e869b63138de535fe3e))
* **state-machine:** avoid phase flap with queued backup jobs ([c912eaf](https://github.com/bemade/odoo-operator/commit/c912eafc23b82a6caec0ac80915122c4924276d1))
* **state-machine:** avoid phase flap with queued backup jobs ([c912eaf](https://github.com/bemade/odoo-operator/commit/c912eafc23b82a6caec0ac80915122c4924276d1))
* **state-machine:** avoid phase flap with queued backup jobs ([38031db](https://github.com/bemade/odoo-operator/commit/38031db2db1f2af17ad5767481db77f18ab22bfd))

## [1.7.0](https://github.com/bemade/odoo-operator/compare/v1.6.5...v1.7.0) (2026-04-15)


### Features

* add database cluster migration (MigratingDatabase / FinalizingDatabaseMigration) ([3fc5a59](https://github.com/bemade/odoo-operator/commit/3fc5a59b28b3e858f687c1b63828580ef8abd5a0))
* database cluster migration ([de9d00b](https://github.com/bemade/odoo-operator/commit/de9d00be4786d1f3e05c3b1c35f27393aef8c267))


### Bug Fixes

* regenerate CRDs during release chart job ([74e5b54](https://github.com/bemade/odoo-operator/commit/74e5b5432c3385c35fb2ba0a578b637311d05f97)), closes [#55](https://github.com/bemade/odoo-operator/issues/55)
* use proper issuer for self-signed cert and CA injection ([9283d90](https://github.com/bemade/odoo-operator/commit/9283d9047dc6653ed25c0ddd191c4b039995890a))
* use proper issuer for self-signed cert and CA injection ([c9844f8](https://github.com/bemade/odoo-operator/commit/c9844f8177efeb39dca141c1f631347a1dabf017))

## [1.6.5](https://github.com/bemade/odoo-operator/compare/v1.6.4...v1.6.5) (2026-04-13)


### Bug Fixes

* split migration finalization into separate phase, fix PVC rebind race ([#69](https://github.com/bemade/odoo-operator/issues/69)) ([7ada598](https://github.com/bemade/odoo-operator/commit/7ada59883209a0d7262d6c7bbf3baedf9b69a2b7))

## [1.6.4](https://github.com/bemade/odoo-operator/compare/v1.6.3...v1.6.4) (2026-04-12)


### Bug Fixes

* split migration finalization into separate phase, fix PVC rebind race ([#67](https://github.com/bemade/odoo-operator/issues/67)) ([ddb2cc5](https://github.com/bemade/odoo-operator/commit/ddb2cc55eabcfad58ac815ceaa5e23ef8216a4bf))

## [1.6.3](https://github.com/bemade/odoo-operator/compare/v1.6.2...v1.6.3) (2026-04-12)


### Bug Fixes

* make CompleteFilestoreMigration idempotent across retries ([#65](https://github.com/bemade/odoo-operator/issues/65)) ([2de6a0e](https://github.com/bemade/odoo-operator/commit/2de6a0e254ac5448f49959489ec2fa77b9f84953))

## [1.6.2](https://github.com/bemade/odoo-operator/compare/v1.6.1...v1.6.2) (2026-04-12)


### Bug Fixes

* add PVC delete and PV patch permissions to operator RBAC ([#62](https://github.com/bemade/odoo-operator/issues/62)) ([c4a2708](https://github.com/bemade/odoo-operator/commit/c4a270829ee2e7285a0731d775b046a826695cd4))

## [1.6.1](https://github.com/bemade/odoo-operator/compare/v1.6.0...v1.6.1) (2026-04-12)


### Bug Fixes

* handle FUSE filesystem restrictions in migration rsync ([#60](https://github.com/bemade/odoo-operator/issues/60)) ([779786f](https://github.com/bemade/odoo-operator/commit/779786f477e61e38aa9b2e63d561fe71148fb2b1))

## [1.6.0](https://github.com/bemade/odoo-operator/compare/v1.5.1...v1.6.0) (2026-04-12)


### Features

* add demo data flag to InitSpec and OdooInitJob CRDs ([#57](https://github.com/bemade/odoo-operator/issues/57)) ([478e032](https://github.com/bemade/odoo-operator/commit/478e032a5dc144a44e4d3e8f1c2ffe8de867e7c7))


### Bug Fixes

* exclude JuiceFS virtual files from migration rsync ([#59](https://github.com/bemade/odoo-operator/issues/59)) ([0b67e4d](https://github.com/bemade/odoo-operator/commit/0b67e4d15e5230ec783ca71d06e9f06bd88f3e58))

## [1.5.1](https://github.com/bemade/odoo-operator/compare/v1.5.0...v1.5.1) (2026-04-12)


### Bug Fixes

* regenerate CRDs with MigratingFilestore phase ([#54](https://github.com/bemade/odoo-operator/issues/54)) ([cf9167d](https://github.com/bemade/odoo-operator/commit/cf9167d9db711e9bb0cd1b85f7768c3d3327df36))

## [1.5.0](https://github.com/bemade/odoo-operator/compare/v1.4.2...v1.5.0) (2026-04-12)


### Features

* automatic filestore StorageClass migration ([#52](https://github.com/bemade/odoo-operator/issues/52)) ([e0f9f01](https://github.com/bemade/odoo-operator/commit/e0f9f013d4cf76ea46f6b971b857c8c34e792a3a))

## [1.4.2](https://github.com/bemade/odoo-operator/compare/v1.4.1...v1.4.2) (2026-04-08)


### Bug Fixes

* pass --with-demo flag when init.demo is true ([#50](https://github.com/bemade/odoo-operator/issues/50)) ([edbac81](https://github.com/bemade/odoo-operator/commit/edbac81a5f489a098d1995fec2e9be0632e7a4b6))

## [1.4.1](https://github.com/bemade/odoo-operator/compare/v1.4.0...v1.4.1) (2026-04-08)


### Bug Fixes

* override PGDATABASE env var on deployments ([#48](https://github.com/bemade/odoo-operator/issues/48)) ([2b22651](https://github.com/bemade/odoo-operator/commit/2b226511c3f56fc2b1836d7f8d9adf82ab19bd98))

## [1.4.0](https://github.com/bemade/odoo-operator/compare/v1.3.1...v1.4.0) (2026-03-31)


### Features

* add demo data flag to InitSpec and OdooInitJob CRDs ([#46](https://github.com/bemade/odoo-operator/issues/46)) ([d92eba3](https://github.com/bemade/odoo-operator/commit/d92eba34040a2142a612504bbe4047cddac0b82a))

## [1.3.1](https://github.com/bemade/odoo-operator/compare/v1.3.0...v1.3.1) (2026-03-27)


### Bug Fixes

* drop database via SQL before restore to handle invalid DBs ([#43](https://github.com/bemade/odoo-operator/issues/43)) ([5794c80](https://github.com/bemade/odoo-operator/commit/5794c8059ca019f4a3400092795e5b1e9b663648))

## [1.3.0](https://github.com/bemade/odoo-operator/compare/v1.2.0...v1.3.0) (2026-03-23)


### Features

* respect scheduledTime on OdooUpgradeJob before transitioning ([#41](https://github.com/bemade/odoo-operator/issues/41)) ([20b67cb](https://github.com/bemade/odoo-operator/commit/20b67cbd20cd9e421c88ab28164329f99df0584a))

## [1.2.0](https://github.com/bemade/odoo-operator/compare/v1.1.0...v1.2.0) (2026-03-17)


### Features

* ensure report.url system parameter points to in-cluster web service ([#40](https://github.com/bemade/odoo-operator/issues/40)) ([4e9f176](https://github.com/bemade/odoo-operator/commit/4e9f176082ac10af7b88fde706a3f6051f39cbee))


### Bug Fixes

* add grace period to cron liveness probe to prevent crash loop ([#38](https://github.com/bemade/odoo-operator/issues/38)) ([17489a4](https://github.com/bemade/odoo-operator/commit/17489a4f3c5f2cc07adfc5681498eab6e658ea88))

## [1.1.0](https://github.com/bemade/odoo-operator/compare/v1.0.0...v1.1.0) (2026-03-04)


### Features

* add Gateway API support via opt-in gatewayRef field ([#36](https://github.com/bemade/odoo-operator/issues/36)) ([c7df401](https://github.com/bemade/odoo-operator/commit/c7df401e1df1547bc1932d7b848d06b66cb26821))

## [1.0.0](https://github.com/bemade/odoo-operator/compare/v0.14.0...v1.0.0) (2026-03-02)


### ⚠ BREAKING CHANGES

* OdooInstances now auto-initialize by default. Set

### Features

* auto-initialize OdooInstance database by default ([#34](https://github.com/bemade/odoo-operator/issues/34)) ([3bdb9b9](https://github.com/bemade/odoo-operator/commit/3bdb9b9aedd81d0f8eb1636821d6b7f821f40951))

## [0.14.0](https://github.com/bemade/odoo-operator/compare/v0.13.12...v0.14.0) (2026-03-02)


### Features

* add optional database name to OdooInstance spec ([#32](https://github.com/bemade/odoo-operator/issues/32)) ([d57cb73](https://github.com/bemade/odoo-operator/commit/d57cb7345df0f65fd4cf7b7c700c8678f08e6f6f))

## [0.13.12](https://github.com/bemade/odoo-operator/compare/v0.13.11...v0.13.12) (2026-03-02)


### Bug Fixes

* move max_cron_threads from hardcoded CLI arg to odoo.conf ([#29](https://github.com/bemade/odoo-operator/issues/29)) ([eb2aeb7](https://github.com/bemade/odoo-operator/commit/eb2aeb7574a1f02c7650c72127f0b36ed4363fb1))

## [0.13.11](https://github.com/bemade/odoo-operator/compare/v0.13.10...v0.13.11) (2026-03-02)


### Bug Fixes

* cron liveness probe v2 ([#27](https://github.com/bemade/odoo-operator/issues/27)) ([297d693](https://github.com/bemade/odoo-operator/commit/297d693fcd81cd6ada41e18a25f03af0f32b970e))

## [0.13.10](https://github.com/bemade/odoo-operator/compare/v0.13.9...v0.13.10) (2026-03-01)


### Bug Fixes

* add v1alpha2 legacy CRD version for Python operator upgrades ([#22](https://github.com/bemade/odoo-operator/issues/22)) ([e3c70d8](https://github.com/bemade/odoo-operator/commit/e3c70d890a9bf534ee2f2087a747a375b9c4458a))

## [0.13.9](https://github.com/bemade/odoo-operator/compare/v0.13.8...v0.13.9) (2026-02-27)


### Bug Fixes

* publish helm chart to GHCR OCI registry ([#19](https://github.com/bemade/odoo-operator/issues/19)) ([32404b0](https://github.com/bemade/odoo-operator/commit/32404b0d6e36faf9973173f44792f3aed54506a9))

## [0.13.8](https://github.com/bemade/odoo-operator/compare/v0.13.7...v0.13.8) (2026-02-26)


### Bug Fixes

* add liveness probe to cron pods to detect dead cron threads ([#17](https://github.com/bemade/odoo-operator/issues/17)) ([ca15d5f](https://github.com/bemade/odoo-operator/commit/ca15d5f65db104404a6e93e1d8b812a495fa6ffa))

## [0.13.7](https://github.com/bemade/odoo-operator/compare/v0.13.6...v0.13.7) (2026-02-26)


### Bug Fixes

* scale down cron deployment during restore to avoid pooler stale connections ([#15](https://github.com/bemade/odoo-operator/issues/15)) ([5d7a522](https://github.com/bemade/odoo-operator/commit/5d7a5226e92c0bda0a10d12e8ff475af9e73661a))

## [0.13.6](https://github.com/bemade/odoo-operator/compare/v0.13.5...v0.13.6) (2026-02-26)


### Bug Fixes

* fold release pipeline into release-please workflow to avoid GITHUB_TOKEN cascade restriction ([#12](https://github.com/bemade/odoo-operator/issues/12)) ([e934f88](https://github.com/bemade/odoo-operator/commit/e934f88b13cde3abefdb132544177a98297d404a))

## [0.13.5](https://github.com/bemade/odoo-operator/compare/v0.13.4...v0.13.5) (2026-02-26)


### Bug Fixes

* trigger release workflow on GitHub release published event ([#10](https://github.com/bemade/odoo-operator/issues/10)) ([ed0c97f](https://github.com/bemade/odoo-operator/commit/ed0c97fc099128d0dbeb2bfce3e93eb7855833d7))

## [0.13.4](https://github.com/bemade/odoo-operator/compare/v0.13.3...v0.13.4) (2026-02-26)


### Bug Fixes

* remove pre-drop for backup.zip restore path to avoid pooler race ([d9c4d26](https://github.com/bemade/odoo-operator/commit/d9c4d262c77e73670288ff6854d9f62ed0006bfa))
* use unprefixed v* tags for release-please to match release workflow trigger ([#8](https://github.com/bemade/odoo-operator/issues/8)) ([893989f](https://github.com/bemade/odoo-operator/commit/893989ff6bf05d7d6824cf506ab33d7f55691ef4))

## [0.13.3](https://github.com/bemade/odoo-operator/compare/odoo-operator-0.13.2...odoo-operator-v0.13.3) (2026-02-26)


### Bug Fixes

* remove pre-drop for backup.zip restore path to avoid pooler race ([d9c4d26](https://github.com/bemade/odoo-operator/commit/d9c4d262c77e73670288ff6854d9f62ed0006bfa))
