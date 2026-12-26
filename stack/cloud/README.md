# cloud

Ships a stack app as a container. [`Containerfile`](Containerfile) tests and builds the [`notes`](../notes/README.md) example in a pinned Rust image, then puts the one static binary in an empty (`scratch`) image: about 300 KB, with no shell, libc or package manager, run as `nobody`. Tracking: [#70](https://github.com/openrattleorg/rattle/issues/70).

```sh
docker build -f stack/cloud/Containerfile -t notes .
docker run --rm --read-only -v notes-data:/data -p 8080:8080 notes
stack/cloud/smoke.sh notes   # what CI checks
```

| Check in `smoke.sh` | Why |
|---|---|
| `/health`, sign up, a taken name gets 409, a note with no session gets 401, add a note, list it, page shows it escaped, a signed-out page shows none, bad body gets 400, sign out ends the session | The app works over a real network, in the real image |
| Runs read-only with every capability dropped, and a tmpfs at `/data` | The app needs no privilege, and writes only its database folder |
| Image user is `65534:65534` | Never root |
| Image under 5 MB | Nothing but the binary crept in |

CI (`.github/workflows/stack-cloud.yml`) builds and smoke-tests on free GitHub runners for Linux x86-64 and arm64 whenever `stack/` changes. It pushes nothing to a registry. To do that from your own repository, see [below](#push-and-deploy-from-github-actions).

The database is the file `/data/notes.db` (`NOTES_DB`), so mount a volume at `/data` to keep the accounts and notes. Set `NOTES_KEY` (32 bytes or more) to keep sessions across restarts, and `NOTES_SECURE=1` behind a proxy that ends TLS; [`notes`](../notes/README.md) says more. The app reads `PORT` (default 8080), as Cloud Run, Fly.io, Railway and most container hosts set it, so the image runs there unchanged.

To get a `fly.toml`, a Cloud Run service or a Kubernetes manifest for the image, use [`deploy`](../deploy/README.md).

It speaks plain HTTP. Those hosts end TLS in front of the container, so keep the container's own port off the public network. If you run the image yourself, put a proxy in front and publish the port to this machine only, `-p 127.0.0.1:8080:8080`: see [HTTPS](../server/README.md#https).

To bump the Rust image, take the new tag's index digest (`docker buildx imagetools inspect rust:TAG`) and update the `FROM` line; the edition 2024 crates need Rust 1.85 or newer.

## Push and deploy from GitHub Actions

Three example workflows for your app's own repository. Each builds the image, pushes it to the cloud's own registry and runs it there. This repository never runs them ([#1424](https://github.com/openrattleorg/rattle/issues/1424)).

| Copy to `.github/workflows/` | Pushes to | Runs it on |
|---|---|---|
| [`deploy-google.yml`](deploy-google.yml) | Artifact Registry | a Cloud Run service |
| [`deploy-aws.yml`](deploy-aws.yml) | Elastic Container Registry (ECR) | a service of Elastic Container Service (ECS) |
| [`deploy-azure.yml`](deploy-azure.yml) | Azure Container Registry | a container app of Container Apps |

**No cloud has run them yet.** `python3 -B stack/cloud/deploy_test.py` runs every step with stand-ins for `docker` and the clouds' command lines, and `stack/test.sh` runs that too. It shows what the steps do, not that a cloud accepts them. Try yours on a service that nobody depends on first.

What they keep to:

- **No stored key.** The job asks GitHub for an identity token that says which repository and environment it runs for. The cloud trades it for a sign-in of its own that ends by itself.
- **The build comes before the sign-in**, so nothing that it runs can find the cloud's credentials.
- **By digest.** The service is given the digest that the registry returned, never a tag that could be moved.
- **Only the image changes.** The service must be there already. Its memory, its variables and its secrets stay as they are.
- **It fails if the new image does not run** at the end, for example because the cloud went back to the old one.
- It uses one action, pinned by its full commit. The rest is the clouds' own command lines, which GitHub's `ubuntu-latest` has.

### Set it up

1. In the repository's settings, make an environment named `production` and let only `main` deploy to it. The cloud trusts this environment, so this rule decides who can deploy.
2. Set the variables that the workflow names in `env`, in that environment. None is a secret.
3. Set `CONTAINERFILE` to the path of your own.
4. In the cloud, trust the issuer `https://token.actions.githubusercontent.com` for one subject only:

   ```
   repo:OWNER/REPOSITORY:environment:production
   ```

   Repositories made or renamed after 15 July 2026 have ids in it, such as `repo:OWNER@ID/REPOSITORY@ID:…`. [GitHub's documentation](https://docs.github.com/en/actions/reference/security/oidc) says which form yours has. Never trust every repository, or every subject.
5. Give that identity these rights and no more:

| Cloud | The identity | Its rights |
|---|---|---|
| Google Cloud | A service account that the subject may act as (`roles/iam.workloadIdentityUser`), through a workload identity provider | `roles/artifactregistry.writer` on the image's repository, `roles/run.developer` on the service, `roles/iam.serviceAccountUser` on the account that the service runs as |
| AWS | A role whose trust policy asks for the subject and for the audience `sts.amazonaws.com` | `ecr:GetAuthorizationToken`, and on the image's repository `ecr:BatchCheckLayerAvailability`, `InitiateLayerUpload`, `UploadLayerPart`, `CompleteLayerUpload` and `PutImage`. `ecs:DescribeServices`, `DescribeTaskDefinition`, `RegisterTaskDefinition` and `UpdateService`, and `iam:PassRole` on the roles of the task |
| Azure | An app registration or a managed identity with a federated credential for the audience `api://AzureADTokenExchange` | `AcrPush` on the registry, `Container Apps Contributor` on the app |

The service itself needs the right to pull from the registry.

### Oracle Cloud

There is no workflow for it. As [Oracle documents it](https://docs.oracle.com/en-us/iaas/Content/Identity/api-getstarted/json_web_token_exchange.htm), an app trades GitHub's token for a sign-in with a client secret of its own, and `docker login` takes [an auth token](https://docs.oracle.com/en-us/iaas/Content/Registry/Tasks/registrypushingimagesusingthedockercli.htm) that lasts until it is deleted. Both are stored keys.
