# Signing a stable Zee release

The Native desktop workflow builds installers on ordinary CI runs. Only a
manual run on `main` with **signed_bundle** selected can create the
`signed-stable` artifact. It never publishes a release or creates a tag.
The detached Ed25519 signatures authenticate update bytes and installer
checksums; they do not replace Apple notarization or Windows Authenticode.

## One-time owner setup

1. On a trusted offline machine with OpenSSL 3 and xxd, outside the checkout,
   use a private directory on encrypted storage. If a signing key already
   exists, **reuse it**: installed versions only trust their compiled key.
   For a new key only:

   ```sh
   umask 077
   mkdir zee-signing && cd zee-signing
   openssl genpkey -algorithm Ed25519 -out private.pem
   openssl pkey -in private.pem -pubout -outform DER -out public.der
   tail -c 32 public.der | xxd -p -c 32
   ```

2. Back up the private PEM encrypted offline. Save only the printed 64 hex
   characters as repository Actions **variable** `ZEE_UPDATE_PUBLIC_KEY`.
   Keep a trusted copy of that public pin for verification. Never derive trust
   from a downloaded release. Do not override the variable per environment.
3. Create the GitHub **environment** `zee-release`, restrict deployments to
   the `main` branch only, require independent review and prevent self-review.
   If these protections are unavailable, do not provision signing.
   Securely transfer the entire unencrypted PEM, including header and footer,
   into its **environment secret** `ZEE_UPDATE_PRIVATE_KEY` only. Never put it
   in a repository secret, build environment, chat, log, command argument or Git.
   Review every workflow requesting that environment before approval.

## Prepare, verify and publish

1. Use a reviewed main commit with a new stable Cargo version greater than
   the latest release. Never retrofit the unsigned v0.5.0 release. Run a fresh
   workflow after changing the public pin; do not reuse earlier artifacts.
2. Dispatch **Native desktop** on main with **signed_bundle**. Before approving
   signing, inspect the exact commit, workflow, native test results, installers
   and unsigned bundle. Signing runs separately without a checkout and checks
   each signature against the build pin. Missing or mismatched keys fail.
3. Extract only `signed-stable` into an empty directory. On Linux with
   OpenSSL 3 and Python 3.10+, from the matching reviewed source checkout,
   use the independently recorded public pin:

   ```sh
   ZEE_UPDATE_PUBLIC_KEY='<trusted 64 hex characters>' python3 scripts/update_feed.py verify /path/to/extracted
   ```

   This checks both signatures, reconstructs the manifest for all five targets,
   and compares all assets to the signed SHA256SUMS. Stop on any error.
4. After release approval, attach **all individual files** unchanged to a
   draft GitHub release tagged `v<version>` at the same commit. Check filenames,
   especially `zee-update.json`, `zee-update.json.sig` and all five
   `zee-<target>-update` assets. Publish as latest stable only after verification.
   Never overwrite a published version. For a faulty release, issue a corrected
   higher version signed with the trusted key.
