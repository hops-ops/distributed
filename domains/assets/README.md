# distributed_assets

Content-addressed asset and asset-pack registry built on `distributed`.
Games and apps register immutable binary metadata, verify `sha256` on
commit, and serve GraphQL read models. Bytes live in S3/R2 (or the
in-memory test double), never in Postgres or a cell.

The crate is content-agnostic: MIME type, size, tags, license and hashes
only. Rendering, Blender and game-specific packing stay in the caller.

## Pieces

- [`Asset`](src/asset.rs) — `#[sourced]` aggregate keyed by lowercase hex
  SHA-256. Tracks MIME type, byte size, storage key/URL, tags, license,
  uploader and verification status.
- [`AssetPack`](src/pack.rs) — immutable versioned bundle of asset IDs and
  hashes (a biome kit, a character pack, a pipeline output set).
- Read models `assets`, `asset_tags`, `asset_pack_versions` and
  `asset_pack_members` for lookup by ID, hash, tag or pack version.
  [`apply_lookup_occurrence`](src/projections.rs) reconciles tag and member
  rows to the stored snapshot. If that snapshot is not visible yet, the
  call records a pending row and returns unavailable so the consumer
  retries or drains after the projection commits.
- Roles `asset-publisher` and `asset-admin`.
- [`StoragePresigner`](src/storage.rs) with [`InMemoryObjectStore`](src/memory.rs)
  and, under feature `s3`, [`S3CompatibleStore`](src/s3.rs) for AWS S3 and
  Cloudflare R2.

## Upload flow

1. Publisher calls `asset.register` with the expected `sha256`, MIME type,
   size, tags and license. The aggregate is `pending`.
2. The storage adapter issues a presigned PUT for `assets/{sha256}`.
3. The client uploads bytes to object storage.
4. `asset.commit` (or [`AssetRegistry::commit_verified`](src/registry.rs))
   reads the object, hashes it, and records `verified` or `failed`. The
   public command does not accept a caller-supplied digest or URL; the
   recorded URL is the object store's canonical locator for the verified
   key.
5. `asset_pack.publish` records an immutable version only when every
   member has a verified attestation loaded from the asset stream.
   Verification stays immutable after commit. The `assets` read model is
   for discovery; it is not the publish authority.

See the crate docs in `src/lib.rs`.

## Package

Use an asset publisher session to inspect metadata. Keep upload credentials and signature generation on the server.

The Rust package is `distributed_assets`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `asset-publisher` using the original model permissions.

- [AssetMetadata](graphql/AssetMetadata.graphql)
- [PackVersions](graphql/PackVersions.graphql)

The npm package `@hops-ops/distributed-domain-assets` exports the GraphQL files under `./graphql/*.graphql`.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/assets check` from the repository root.
