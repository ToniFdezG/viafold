# Release the Python package and command

Use one reviewed commit, one [platform run](../.github/workflows/platforms.yml)
and one set of files. A second build can change the bytes even at the
[same revision](installation.md#prepare-a-local-candidate). Keep the
original downloads, job links and checksums outside Git.

## Check the release scope

- Review the [notes](../RELEASES.md), [compatibility policy](upgrading.md), readable graph
  formats, rollback revision and [distribution terms](../THIRD_PARTY.md#binary-distribution-terms).
  Repeat the [offline install](installation.md#verify-an-offline-installation)
  and [project page checks](installation.md#check-the-python-project-page).
- Check that the release version in Cargo, the [target list](../scripts/collect_release.py),
  the [publishing workflow](../.github/workflows/publish.yml) and the
  protected environment agree. For 0.1.0 use the tag `v0.1.0`.
- Update the [README](../README.md) CLI badge, its alternative text and
  the download link together. The [metadata test](../scripts/test_release_metadata.py)
  checks the badge version and release tag against Cargo. After publication,
  open the rendered badge and check the downloads for each listed platform.
- Get approval for each public destination. Check existing versions
  before starting. Configure [Trusted Publishing](https://docs.pypi.org/trusted-publishers/using-a-publisher/)
  for `ToniFdezG/viafold`, workflow file `publish.yml` and environment
  `pypi`. Restrict that environment to the exact release **tag**.
  A [pending publisher](https://docs.pypi.org/trusted-publishers/creating-a-project-through-oidc/)
  does not reserve a project name. Never add a registry token to the repo.
- Verify the pull request and the integrated revision in Actions.
  Check out that commit on a clean local `main`. Confirm that the
  remote still points to it.

## Review a maintenance change

Consult the [response policy](../SECURITY.md#supported-releases-and-response)
before sharing any details. Work in a clean, private checkout for
undisclosed fixes. Verify the affected dependency chain, patch and
lockfile diff. Align both crate versions, the exact kernel dependency,
the command, workflow gates and tests before preparing a new release.
Update the environment rule and publisher only through an approved
release handoff.

A workspace version change alone can change the Cargo graph digest
in [the distribution inventory](../licenses/rust/DEPENDENCIES.txt).
After reviewing the dependency graph and licenses, regenerate that
inventory and check each modified file.

```sh
. ./scripts/env.sh
uv run --no-project --python 3.13 python -IB scripts/check_notices.py --write
git diff -- Cargo.toml crates/kernel/Cargo.toml Cargo.lock licenses
shasum -a 256 licenses/rust/DEPENDENCIES.txt
```

After manual review, update only the approved entries in
[the checksum list](../licenses/SHA256SUMS). Run `./scripts/provenance`,
`./scripts/check`, `./scripts/demo` and the
[advisory check](../SECURITY.md#check-public-advisories). Verify the
guarded preview, upgrade, rollback and public release checks separately.

### Repeat the maintenance drill

The [synthetic test](../scripts/test_advisories.py) injects a fictional
advisory on a transitive package and verifies that the patched inventory
clears it. In a disposable copy of
[0.1.0](https://github.com/ToniFdezG/viafold/tree/v0.1.0), we also
simulated private triage with a temporary lockfile, restored the
reviewed dependency and compared the whole lock before building.
We tried a local patch version. Both a stale inventory and a stale
checksum failed their checks. After review, the workspace tests, demo,
guarded wheel, CLI and rollback to 0.1.0 passed on macOS ARM64.
No real advisory or release was created. Repeat on each supported
platform before shipping a fix.

## Verify the rollback pair

Compare with [the published version](upgrading.md#rehearse-a-switch).
Run these steps from the checkout with a new directory for the files.
The download step needs GitHub CLI access, curl and network access.
Use `ubuntu-24.04` on Linux x86_64, `macos-15` on macOS ARM64 or
`windows-2025` on Windows x86_64. The host name here selects the
expected package tag and architecture. For example, on macOS ARM64
run

```sh
gh release download v0.1.0 --repo ToniFdezG/viafold --dir dist/published
uv run --no-project --python 3.13 python -IB scripts/check_previous.py \
    dist/published dist/previous --host macos-15
```

The [verifier](../scripts/check_previous.py) checks all release
assets against the [pinned provenance](../scripts/check_first_use.py).
It downloads one wheel from a reviewed PyPI file location. The
wheel digest and embedded command must match before the files enter
`dist/previous`. Pass `--previous dist/previous` to the candidate preparation
step. Consumer tests use only the local files and loopback. Keep the
baseline when a download or a check fails and investigate before
proceeding.

To change the baseline, review the release revision, provenance
digest, wheel locations and first-use examples together. Check the
version in both download workflows and the [regression tests](../scripts/test_previous.py).
Use a new location for the new pair. Keep the earlier files available
until rollback has been verified.

## Rehearse without uploading

Regular platform jobs build the guarded preview and a separate
[distribution wheel](installation.md#test-distribution-metadata).
Each host installs the wheel and standalone command offline, runs
the synthetic example, switches from the earlier pair and restores
it. Twine checks the distribution metadata. The host checks both
packages against the source before printing the candidate record.

The [checkout test](../scripts/test_package.py) exports the Python
files, typing marker, notices and example inputs with Git line ending
conversion both enabled and disabled. A wheel must match the same
source bytes on every review host. If the copies differ, correct the
[checkout rules](../.gitattributes) and start a new build from the
reviewed fix. Never edit a retained archive to make it pass.

Pull requests, pushes and manual runs with an empty `retain_revision`
discard the packages. The [script tests](../scripts/test_collect_release.py)
also exercise missing, damaged and mixed inputs without uploading.
A local check cannot establish control of a PyPI project.

## Retain one approved build

[Workflow artifacts](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/download-workflow-artifacts)
in this public repository are accessible to signed-in readers.
After approval, dispatch the platform workflow on `main` with its
**full commit**. If the branch moves, stop and review the new commit.

```sh
revision=$(git rev-parse HEAD)
gh workflow run platforms.yml --ref main -f retain_revision="$revision"
```

Record the returned run ID as `run`. Check the repository, workflow,
event, branch and SHA. Wait for all three native jobs. Each retains
one artifact for seven days, subject to repository limits. A failed
job or an incomplete set cannot be used. Start with new directories.

```sh
gh run watch "$run" --exit-status
gh run download "$run" --dir dist/incoming
./scripts/with_release_tools scripts/collect_release.py dist/incoming --run-id "$run" \
  --out-dir dist/verified
(cd dist/verified/cli && shasum -a 256 -c SHA256SUMS)
```

Compare the three printed `CANDIDATE.json` digests and both file
digests per host with the successful jobs. The
[collector](../scripts/collect_release.py) checks the source revision,
run ID, filename, version, OS, CPU, wheel records, notices, rendered
page, examples and command contents. It inspects foreign binaries
without running them. The destination appears only after every check
passes. The manifest is an unsigned record. A digest by itself cannot
identify a publisher.

| Directory | Contents | Destination |
| --- | --- | --- |
| `python/` | Three versioned wheels | PyPI |
| `cli/` | Three ZIPs, three sidecars, `SHA256SUMS` and `PROVENANCE.json` | GitHub Releases |

The provenance record binds all six package hashes to the source
and workflow. Save its reviewed SHA-256 as `approved`. Keep both
the record and the original files after the workflow artifacts expire.

## Publish and verify the command

Create the annotated tag at the reviewed commit. Verify the remote
tag target. Create a draft with the exact contents of `cli/` and
the reviewed notes. Check every asset name, size and digest against
the local copy before publishing. Download the public files into
another empty folder, verify the checksums and compare the bytes.
Run the [bundled example](installation.md#try-the-bundled-cli-example)
on the review host. Keep the previous command and its graph available.
After the Python upload, [test both public channels](#test-the-public-downloads)
on all three target hosts.

## Verify the handoff to PyPI

Run the following check from the release tag after the public command
is available. Leave `publish` at its default value of `false`.

```sh
gh workflow run publish.yml --ref v0.1.0 \
  -f build_run="$run" -f provenance_sha256="$approved"
```

The verification job checks the successful source run against the tag
and the public provenance digest against the reviewed value. It downloads
the original build, recomputes the record and compares every CLI asset
with GitHub. It stages just the verified wheels for one day. Inspect
the job results and confirm that the publishing job was skipped.

## Publish and verify Python

After approval, repeat the same dispatch with `-f publish=true` and
the same two inputs. The protected job has only two steps. It downloads
the checked wheels and uses the [PyPA action](https://github.com/pypa/gh-action-pypi-publish)
with short-lived credentials and attestations. It does not check out
the repository, run its code or rebuild anything.

If an upload stops partway through, first inventory the public files
and compare their hashes. Stop on any difference. Keep the exact
builds for recovery. Never move a published tag, replace a published
file, silently skip an existing file or retry a build under the same
version to change its contents.

## Rehearse a partial upload

Keep the original three wheels, the eight GitHub assets and their
approved provenance digest after publication. Save a snapshot of the
[PyPI version endpoint](https://docs.pypi.org/api/json/#get-a-release).
The [offline rehearsal](../scripts/check_recovery.py) targets the
[pinned rollback release](../scripts/check_first_use.py). It has no
upload, delete, tag or credential operation.

Use `work` for a private directory outside the checkout with `cli/`
and `python/` from the reviewed build. The following download only
reads the inventory. Run it while all three files are available.

```sh
curl --disable --proto '=https' --fail --silent --show-error \
  --max-time 60 --max-filesize 4194304 \
  https://pypi.org/pypi/viafold/0.1.0/json --output "$work/version.json"
uv run --offline --no-project --python 3.13 python -IB \
  scripts/check_recovery.py "$work/cli" "$work/python" "$work/version.json"
```

The check verifies the GitHub inventory, version, commit and hashes
against the reviewed record. It rejects a missing, withdrawn, extra
or changed wheel. It then hides each subset of the three files in
turn. For each of the eight states it copies just the missing originals
to a new temporary directory and compares the union to the approved set.
If all files are present, that directory stays empty. The
[guard tests](../scripts/test_recovery.py) check the Cargo versions,
preview classifier, tag conditions of both workflows and the boundaries
of the job that can upload. Review the external environment rule and
Trusted Publisher separately before any real dispatch.

During an incident, pause publication. Compare the public inventory and
attestations with the approved record and retained originals. Check a
fresh snapshot before any recovery. A failed request or a stale view
cannot establish that a file is missing. The standard job submits the
whole set. **Do not rerun it on a partial upload.** Recover missing
originals through a separately approved, reviewed handoff limited to
those names and hashes. If any evidence differs, the original is gone
or this handoff is unavailable, stop and prepare a new version. Repeat
the [public checks](#test-the-public-downloads) after recovery.

### Withdraw a faulty version

Record the affected builds and a verified fallback. For a security
issue follow [private reporting](../SECURITY.md) before publishing
details. With approval, [yank the release](https://docs.pypi.org/project-management/yanking/)
on PyPI with the reason and fallback. Warn CLI users in the release
notes. Preserve existing files, tags and checksums. Deliver the fix
under a new version.

A [yanked file](https://packaging.python.org/en/latest/specifications/file-yanking/)
can still be selected by an exact pin or an existing lock. The rehearsal
builds a temporary [Simple index](https://packaging.python.org/en/latest/specifications/simple-repository-api/)
containing two metadata-only packages for a fictional project.
Six offline `uv lock` runs produce the following results.

| Example requirement | Before yanking 1.2.4 | After yanking 1.2.4 |
| --- | --- | --- |
| `>=1.2.3,<1.3` | 1.2.4 | 1.2.3 |
| `==1.2.4` | 1.2.4 | 1.2.4 |
| `==1.2.3` | 1.2.3 | 1.2.3 |

For a Viafold incident, choose a version verified for that incident.
If 0.1.0 is the known good version, use
`uv add --no-sync "viafold==0.1.0"` in the consumer project. Review
the registry and hashes in the regenerated lock before running
`uv sync --frozen --no-build`. Restore the matching CLI and a compatible saved
graph using the [rollback guide](upgrading.md#rehearse-a-switch).
Check the first matrix, deadline and a representative local query
before resuming service. A local rehearsal never changes PyPI state.

## Test the public downloads

Check the three filenames, SHA-256 values and attestations on PyPI.
Run the [read-only workflow](../.github/workflows/check-release.yml)
on the tag using the digest from the original release review.

```sh
gh workflow run check-release.yml --ref v0.1.0 -f provenance_sha256="$approved"
```

Each host downloads the CLI assets and verifies all eight files. It
tests the bundled command, then resolves the pinned package from PyPI
in a fresh project outside the checkout. The [consumer check](../scripts/check_published.py)
inspects the file names and hashes in the [uv lockfile](https://docs.astral.sh/uv/concepts/projects/layout/#the-lockfile)
before installing from that exact resolution. The install uses no
previous cache, local wheel, compiler or source distribution.

Check that both channels deliver the same native command. Run the
[matrix](python.md#try-a-matrix-offline), deadline, closure and local
build examples. Keep the job links and test [agent discovery](agents.md#measure-discovery-separately)
in separate sessions. A local rehearsal cannot verify either public channel.

### Repeat first-use checks

The [read-only workflow](../.github/workflows/first-use.yml) runs from
the development branch when the example, instructions or verifier
change. It compares current examples with the public 0.1.0 binaries.
The tag check above still tests the original release and all of its
project page examples. The newer `demo` command is absent from 0.1.0.

To repeat on Ubuntu 24.04 from a clean checkout, use uv 0.14.0 and
a fresh download directory. Use `--host macos-15` or
`--host windows-2025` for the corresponding runners. The commands
below use Bash. The [verifier](../scripts/check_first_use.py) invokes
the platform's own tools for extraction and redirection. Omit
`--notebook` on Windows.

```sh
downloads=$(mktemp -d)
gh release download v0.1.0 --repo ToniFdezG/viafold --dir "$downloads"
uv python install --no-bin 3.11 3.13 3.15
uv run --no-project --python 3.13 --managed-python --no-build \
  python -IB scripts/check_first_use.py "$downloads" --host ubuntu-24.04 \
  --minimum "$(uv python find --managed-python 3.11)" \
  --current "$(uv python find --managed-python 3.15)" --notebook
```

The manifest digest and source revision are pinned in the verifier.
It checks all ZIPs, sidecars and wheel hashes before running the
corresponding files. Each shell or Python example runs outside the
checkout with an empty executable search path. The notebook runs
separately with Jupyter tools. Review the [original manifest digest](../RELEASES.md#010)
and update the version, checks and expected outputs together when
changing this baseline.

### Update the software citation

After a verified release, set [CITATION.cff](../CITATION.cff) to the
published version, full commit, release URL and UTC release date. Keep
the previous citation while a new version is being prepared. Check
the rendered citation and compare it with the tag and release record.

```sh
uv run --python 3.13 --no-project --with cffconvert==2.0.0 \
  --with "ruamel.yaml<0.18" cffconvert --infile CITATION.cff --validate
```

Update the [reproduction guide](reference-checks.md#cite-a-reproducible-result)
when an example has been repeated. Preserve the versions used for
older results.

## Publish the Linux image

Release the image independently of the Python and CLI archives. Set
[`docker/VERSION`](../docker/VERSION) to the Cargo version plus a
container revision, for example `0.1.0-r1`. Increment the revision for
a new image even if the command reports the same version. Never reuse
a tag. Review the [build context](../.dockerignore), pinned base images,
[notices](../THIRD_PARTY.md#binary-distribution-terms) and [example](docker.md).
Get approval for the upload and for public visibility. The first
[change to public visibility](https://docs.github.com/en/packages/learn-github-packages/configuring-a-packages-access-control-and-visibility)
is permanent.

Start on a clean, verified `main` matching GitHub. Keep that revision
through the public download checks. [Routine runs](../.github/workflows/containers.yml)
have read-only access and discard the images. To retain the reviewed
native builds for one day, run

```sh
revision=$(git rev-parse HEAD)
gh workflow run containers.yml --ref main -f retain_revision="$revision"
```

Check the event, revision and both native jobs. Each runner reloads
its OCI image, compares the CLI output and tests the private service.
The [index builder](../scripts/container_index.py) checks each layer
and the image configuration before joining the two manifests. Set
`build_run` to the successful run ID. In an empty directory, inspect
the artifact and compare its index digest with the job summary.

```sh
gh run download "$build_run" --repo ToniFdezG/viafold --name viafold-image --dir candidate
skopeo inspect --raw oci:candidate:viafold > index.json
jq . index.json
digest=sha256:$(sha256sum index.json | cut -d' ' -f1)
echo "$digest"
```

Check the revision, source, tag, Linux AMD64 and Linux ARM64 descriptors.
Keep this digest separate from the artifact ZIP checksum and individual
platform digests. From the checkout, [rehearse the handoff](../.github/workflows/publish-image.yml).

```sh
gh workflow run publish-image.yml --ref main -f build_run="$build_run" \
  -f index_digest="$digest" -f publish=false
```

Confirm the review passed and the write job was skipped. After approval,
repeat that command with `-f publish=true`. No rebuild takes place. The
publisher checks an existing version for identical bytes and verifies the
versioned index before updating `latest`. If a registry lookup fails,
stop and inspect the error. Never bypass a version conflict.

For the first upload, check the package owner, repository link and files
before making the package public in GitHub Packages. Verify anonymous
access immediately, while main still points to the build.

```sh
gh workflow run containers.yml --ref main -f public_digest="$digest"
```

Both native hosts must resolve the versioned tag, `latest` and digest to
the same index without credentials. Each pulls by digest and repeats the
CLI and Compose tests. Record links to the build, publication, download
checks and digest in the [roadmap](../ROADMAP.md#ship-an-official-docker-image).
Keep the previous digest and graph available. [Test rollback](docker.md#verify-the-image)
on a disposable volume before switching a deployment. If the graph
format changed, restore the original graph alongside its matching image.
