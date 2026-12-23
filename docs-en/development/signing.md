# REVO update signing

REVO uses Minisign to verify the integrity of its installer and release notes. It does not reuse Argus signing keys.

## Key setup

Create a project-owned key and follow the [update signing setup guide](../../SIGNING_SETUP.md). Keep the private key in GitHub Actions Secrets; never commit it or send it in chat.

## What the release workflow signs

The [REVO release workflow](../../.github/workflows/revo-release.yml) signs the Windows x64 installer and release notes, then verifies their signatures before publishing them to GitHub Releases.

- Only the public key is stored in resources/app.json.
- The private key and its password are stored in GitHub Secrets.
- ML-DSA keys are optional and are not enabled in the current configuration.
- Authenticode signing is not currently configured. Minisign is used for REVO's update integrity verification.

Do not publish a release until the public and private keys have been verified as a matching pair.
