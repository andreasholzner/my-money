//! The versions (US-77, US-78): the one the server runs, against the app in
//! the browser and against the default branch on GitHub.
//!
//! The deploy stays manual from the notebook, so GitHub is only asked how
//! the deployed commit compares to its default branch. The repository is
//! public: it is asked without a token, within GitHub's 60 requests an hour
//! per address, so the answer is kept while the server runs. A machine
//! stopped when idle asks again on its next start.

use std::sync::Arc;
use std::time::{Duration, Instant};

use my_money_types::{ThingToDo, Upstream, Version};
use serde::Deserialize;

/// How long a failed comparison stands before GitHub is asked again; a
/// successful one stands until the server stops.
const FAILURE_KEPT: Duration = Duration::from_secs(10 * 60);

/// How long one request to GitHub may take: the things to do wait for it.
const GITHUB_TIMEOUT: Duration = Duration::from_secs(3);

/// Compares a commit to the default branch (US-78): blocking, run off the
/// async threads.
pub trait Compare: Send + Sync + 'static {
    fn compare(&self, commit: &str) -> anyhow::Result<Upstream>;
}

/// The deployed version and how it compares to the default branch, kept
/// for this run of the server. Clones share what is kept.
#[derive(Clone)]
pub struct Versions {
    deployed: Option<Version>,
    github: Arc<dyn Compare>,
    kept: Arc<tokio::sync::Mutex<Option<(Upstream, Instant)>>>,
}

impl Versions {
    /// The server runs `deployed`, which `github` compares.
    pub fn new(deployed: Option<Version>, github: impl Compare) -> Versions {
        Versions {
            deployed,
            github: Arc::new(github),
            kept: Arc::default(),
        }
    }

    /// A server whose build was not told its version, as on the notebook:
    /// it never asks GitHub.
    #[cfg(test)]
    pub fn unversioned() -> Versions {
        Versions::new(None, GitHub::new("http://127.0.0.1:9", "owner/app"))
    }

    /// Asks GitHub now, so the first things to do after a start need not wait
    /// for it.
    pub fn compare_soon(&self) {
        let versions = self.clone();
        tokio::spawn(async move { versions.upstream().await });
    }

    /// The version the server runs, if its build was told.
    pub fn deployed(&self) -> Option<&Version> {
        self.deployed.as_ref()
    }

    /// The line of the things to do for an app built from `app` (US-77):
    /// due when the server runs another version. Nothing when either is not
    /// known: a reload would not change that.
    pub fn reload_line(&self, app: Option<&str>) -> Option<ThingToDo> {
        match (app, &self.deployed) {
            (Some(app), Some(deployed)) if app != deployed.commit => Some(ThingToDo::Reload),
            _ => None,
        }
    }

    /// The deploy's line (US-78): due when the default branch has commits
    /// the deployed version lacks.
    pub async fn deploy_line(&self) -> Option<ThingToDo> {
        match self.upstream().await {
            Upstream::Behind { commits } => Some(ThingToDo::Deploy { commits }),
            Upstream::Same | Upstream::Newer | Upstream::NotOnGitHub | Upstream::Unknown => None,
        }
    }

    /// How the deployed version compares to the default branch: as kept, or
    /// asked of GitHub once in this run, a failure again after
    /// [`FAILURE_KEPT`]. Callers at the same time wait for the one answer.
    pub async fn upstream(&self) -> Upstream {
        let Some(deployed) = &self.deployed else {
            return Upstream::Unknown;
        };
        let mut kept = self.kept.lock().await;
        if let Some((upstream, at)) = *kept
            && (upstream != Upstream::Unknown || at.elapsed() < FAILURE_KEPT)
        {
            return upstream;
        }
        let github = Arc::clone(&self.github);
        let commit = deployed.commit.clone();
        let answer = tokio::task::spawn_blocking(move || github.compare(&commit)).await;
        let upstream = match answer {
            Ok(Ok(upstream)) => upstream,
            Ok(Err(error)) => {
                tracing::warn!("Comparing the deployed version on GitHub failed: {error:#}");
                Upstream::Unknown
            }
            Err(error) => {
                tracing::error!("Comparing the deployed version on GitHub failed: {error}");
                Upstream::Unknown
            }
        };
        *kept = Some((upstream, Instant::now()));
        upstream
    }
}

/// GitHub's REST API (US-78) at `api` (`https://api.github.com`), for the public
/// `repository` (`owner/name`).
pub struct GitHub {
    api: String,
    repository: String,
    agent: ureq::Agent,
}

impl GitHub {
    pub fn new(api: &str, repository: &str) -> GitHub {
        GitHub {
            api: api.trim_end_matches('/').to_string(),
            repository: repository.to_string(),
            agent: ureq::Agent::config_builder()
                .http_status_as_error(false)
                .timeout_global(Some(GITHUB_TIMEOUT))
                .build()
                .into(),
        }
    }

    /// The answer for `path` under the repository; `None` if GitHub does not
    /// know it.
    fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> anyhow::Result<Option<T>> {
        let url = format!("{}/repos/{}{path}", self.api, self.repository);
        let mut response = self
            .agent
            .get(&url)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .call()?;
        let status = response.status();
        if status == 404 {
            return Ok(None);
        }
        if !status.is_success() {
            anyhow::bail!("GitHub answered {url} with {status}");
        }
        Ok(Some(response.body_mut().read_json()?))
    }
}

impl Compare for GitHub {
    /// Asks for the default branch, then compares `commit` to it: what the
    /// branch has that the commit lacks is `behind_by`.
    fn compare(&self, commit: &str) -> anyhow::Result<Upstream> {
        #[derive(Deserialize)]
        struct Repository {
            default_branch: String,
        }
        #[derive(Deserialize)]
        struct Comparison {
            status: String,
            behind_by: u64,
        }
        let Some(Repository { default_branch }) = self.get("")? else {
            anyhow::bail!("GitHub does not know the repository {}", self.repository);
        };
        let Some(comparison) =
            self.get::<Comparison>(&format!("/compare/{default_branch}...{commit}"))?
        else {
            return Ok(Upstream::NotOnGitHub);
        };
        match comparison.status.as_str() {
            "identical" => Ok(Upstream::Same),
            "ahead" => Ok(Upstream::Newer),
            "behind" | "diverged" => Ok(Upstream::Behind {
                commits: comparison.behind_by,
            }),
            other => anyhow::bail!("GitHub compared with an unknown status {other:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, extract::Path, http::StatusCode, routing::get};
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const MAIN: &str = "1111111111111111111111111111111111111111";
    const AHEAD: &str = "2222222222222222222222222222222222222222";
    const BEHIND: &str = "3333333333333333333333333333333333333333";
    const OFF_THE_BRANCH: &str = "4444444444444444444444444444444444444444";
    const NOT_PUSHED: &str = "5555555555555555555555555555555555555555";

    /// GitHub as it answers for a repository whose default branch is
    /// `trunk` at [`MAIN`], counting the requests.
    async fn fake_github() -> (String, Arc<AtomicUsize>) {
        let requests = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&requests);
        let app = Router::new()
            .route(
                "/repos/owner/app",
                get(|| async { Json(json!({ "default_branch": "trunk", "private": false })) }),
            )
            .route(
                "/repos/owner/app/compare/{spec}",
                get(|Path(spec): Path<String>| async move {
                    let (status, ahead_by, behind_by) = match spec.as_str() {
                        s if s == format!("trunk...{MAIN}") => ("identical", 0, 0),
                        s if s == format!("trunk...{AHEAD}") => ("ahead", 2, 0),
                        s if s == format!("trunk...{BEHIND}") => ("behind", 0, 3),
                        s if s == format!("trunk...{OFF_THE_BRANCH}") => ("diverged", 1, 4),
                        _ => return Err(StatusCode::NOT_FOUND),
                    };
                    Ok(Json(json!({
                        "status": status,
                        "ahead_by": ahead_by,
                        "behind_by": behind_by,
                        "total_commits": ahead_by,
                    })))
                }),
            )
            .layer(axum::middleware::from_fn(
                move |request: axum::extract::Request, next: axum::middleware::Next| {
                    counted.fetch_add(1, Ordering::SeqCst);
                    next.run(request)
                },
            ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (url, requests)
    }

    fn deployed(commit: &str) -> Option<Version> {
        Some(Version {
            commit: commit.into(),
            date: "2026-12-19T17:19:59Z".into(),
        })
    }

    async fn upstream_of(api: &str, commit: &str) -> Upstream {
        Versions::new(deployed(commit), GitHub::new(api, "owner/app"))
            .upstream()
            .await
    }

    #[tokio::test]
    async fn github_says_whether_the_deployed_version_is_the_default_branchs_newer_or_behind() {
        let (api, _) = fake_github().await;

        assert_eq!(upstream_of(&api, MAIN).await, Upstream::Same);
        assert_eq!(upstream_of(&api, AHEAD).await, Upstream::Newer);
        assert_eq!(
            upstream_of(&api, BEHIND).await,
            Upstream::Behind { commits: 3 }
        );
    }

    #[tokio::test]
    async fn a_version_off_the_default_branch_is_behind_by_the_commits_it_lacks() {
        let (api, _) = fake_github().await;

        assert_eq!(
            upstream_of(&api, OFF_THE_BRANCH).await,
            Upstream::Behind { commits: 4 }
        );
    }

    #[tokio::test]
    async fn a_commit_never_pushed_is_not_on_github() {
        let (api, _) = fake_github().await;

        assert_eq!(upstream_of(&api, NOT_PUSHED).await, Upstream::NotOnGitHub);
    }

    #[tokio::test]
    async fn github_out_of_reach_compares_as_unknown() {
        // The discard port is closed on any test machine.
        assert_eq!(
            upstream_of("http://127.0.0.1:9", MAIN).await,
            Upstream::Unknown
        );
    }

    #[tokio::test]
    async fn github_is_asked_once_while_the_server_runs() {
        let (api, requests) = fake_github().await;
        let versions = Versions::new(deployed(BEHIND), GitHub::new(&api, "owner/app"));

        for _ in 0..3 {
            assert_eq!(
                versions.clone().upstream().await,
                Upstream::Behind { commits: 3 }
            );
        }

        // The repository for its default branch, and the comparison.
        assert_eq!(requests.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_server_not_told_its_version_does_not_ask_github() {
        let (api, requests) = fake_github().await;
        let versions = Versions::new(None, GitHub::new(&api, "owner/app"));

        assert_eq!(versions.upstream().await, Upstream::Unknown);
        assert_eq!(versions.deploy_line().await, None);
        assert_eq!(requests.load(Ordering::SeqCst), 0);
    }
}
