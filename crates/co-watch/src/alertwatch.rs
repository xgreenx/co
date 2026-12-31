//! The site alerts of each cluster's Alertmanager and the site's daily numbers from its Prometheus, read through the
//! API server's service proxy with `kubectl get --raw` (`build/alerts.toml`). The watcher reads the alerts every
//! `ALERT_WATCH` and tells the file's address once when an alert starts firing and once when it clears. At the first
//! pass at or after `daily` UTC each day it sends the managers one line per cluster.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        hash_map::Entry,
    },
    convert::Infallible,
    fmt,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Build,
    Command,
    CommandRunner,
    ConfigError,
    MANAGER,
    Minute,
    UrlWord,
    company::{
        DAILY_ALERT,
        OWNER,
    },
};
use co_store::{
    called::called,
    stamp::UtcDay as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
    ToSpan,
    civil::{
        Date,
        Time,
    },
    tz::TimeZone,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    day::DAY,
    duty::{
        Duty,
        ON_CALL,
        Tell,
    },
    quote::Quote,
    tried::{
        PATIENCE,
        Tried,
        TryKey,
    },
};
use co_messages::messages::record::Wake;

/// The table in the build folder.
const FILE: &str = "alerts.toml";
/// How often the alerts are read: nothing announces a firing alert to this Mac, so a timer reads it, seldom enough to
/// cost each cluster's API server nothing.
pub const ALERT_WATCH: Duration = Duration::from_secs(300);
/// Labels every alert of a cluster carries alike, left out of the told text.
const SHARED_LABELS: [&str; 4] = ["alertname", "cluster", "env", "prometheus"];
/// The series counts the runs started in the 6 h before each scrape: four reads 6 h apart cover the day.
const WINDOW: SignedDuration = SignedDuration::from_hours(6);
const DAY_READS: i32 = 4;
/// Alertmanager keeps alerts in memory: after a restart it lists none until Prometheus resends them, within a minute
/// or two. An alert clears only once two reads in a row miss it.
const MISSES_TO_CLEAR: u32 = 2;
/// Texts per cluster per pass for each of started and cleared; the rest go in one line.
const TOLD_MAX: usize = 5;

/// How long one `kubectl get --raw` may take before it is ended.
const KUBECTL: Duration = Duration::from_secs(30);
/// How much of kubectl's standard error a failure names.
const STDERR_CUT: usize = 300;

/// One GET through the API server of a kubectl context: `kubectl --context <context> get --raw <path>`.
pub trait Kube {
    /// The answer's body.
    fn get(&self, context: &str, path: &str) -> Result<String, ClusterError>;
}

/// A cluster's Alertmanager or Prometheus did not answer, or answered in another shape. The text never holds the
/// answer's bytes.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ClusterError(String);

impl ClusterError {
    /// The error that `reason` says.
    pub fn new(reason: impl Into<String>) -> ClusterError {
        ClusterError(reason.into())
    }
}

/// Why `build/alerts.toml` gives no source.
#[derive(Debug, thiserror::Error)]
pub enum AlertsError {
    /// The file did not read or parse.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// `daily` is no time of day.
    #[error("the alert source's daily '{text}' is no time of day: {source}")]
    Daily {
        /// The text as written.
        text: String,
        /// What reading it failed with.
        #[source]
        source: jiff::Error,
    },
    /// A name is no plain identifier, so Alertmanager's filter would read it as a pattern.
    #[error("the alert name '{0}' is not letters, digits and underscores")]
    Name(String),
    /// The series is no plain identifier, so Prometheus would read it as part of the query.
    #[error("the series '{0}' is not letters, digits and underscores")]
    Series(String),
    /// Two clusters name one deployment, whose told alerts each one's pass would replace.
    #[error(
        "the deployment '{0}' is named by two clusters; each [[cluster]] needs its own"
    )]
    Deployment(String),
}

/// A name that is none of Kubernetes', and would be read as another part of the API server's path.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KubeNameError {
    /// A namespace that is no label.
    #[error("the namespace '{0}' is not lowercase letters, digits and inner dashes")]
    Namespace(String),
    /// A Service that is no label with a port.
    #[error("the Service '{0}' is not its name and port, such as alertmanager:9093")]
    Service(String),
}

/// Whether `text` is a label of Kubernetes: up to 63 lowercase letters, digits and inner dashes.
fn is_label(text: &str) -> bool {
    (1..=63).contains(&text.len())
        && !text.starts_with('-')
        && !text.ends_with('-')
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A namespace of a cluster.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Namespace(String);

impl TryFrom<String> for Namespace {
    type Error = KubeNameError;

    fn try_from(name: String) -> Result<Namespace, KubeNameError> {
        match is_label(&name) {
            true => Ok(Namespace(name)),
            false => Err(KubeNameError::Namespace(name)),
        }
    }
}

/// A Service of a cluster and its port, as `alertmanager:9093`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Service(String);

impl TryFrom<String> for Service {
    type Error = KubeNameError;

    fn try_from(text: String) -> Result<Service, KubeNameError> {
        match text.split_once(':') {
            Some((name, port)) if is_label(name) && is_label(port) => Ok(Service(text)),
            _ => Err(KubeNameError::Service(text)),
        }
    }
}

/// A cluster by its kubectl context, and the deployment it runs, as messages name it. Its monitoring is found by the
/// names that the kube-prometheus-stack chart gives, but where the file says others.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cluster {
    /// The kubectl context.
    pub context: String,
    /// The deployment, as messages name it.
    pub deployment: String,
    /// The namespace of its monitoring.
    #[serde(default = "Cluster::namespace")]
    pub namespace: Namespace,
    /// Its Alertmanager.
    #[serde(default = "Cluster::alertmanager")]
    pub alertmanager: Service,
    /// Its Prometheus.
    #[serde(default = "Cluster::prometheus")]
    pub prometheus: Service,
}

impl Cluster {
    fn namespace() -> Namespace {
        Namespace("monitoring".to_owned())
    }

    fn alertmanager() -> Service {
        Service("kube-prometheus-stack-alertmanager:9093".to_owned())
    }

    fn prometheus() -> Service {
        Service("kube-prometheus-stack-prometheus:9090".to_owned())
    }

    /// The API server's path to `route` of `service`, one of its monitoring.
    fn path(&self, service: &Service, route: &str) -> String {
        let (Namespace(namespace), Service(service)) = (&self.namespace, service);
        format!("/api/v1/namespaces/{namespace}/services/{service}/proxy/{route}")
    }
}

/// `build/alerts.toml` as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AlertsFile {
    cluster: Vec<Cluster>,
    names: Vec<String>,
    series: String,
    to: String,
    daily: String,
}

/// The alerts read from each cluster, the address told of them, and when the daily line goes to the managers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertSource {
    clusters: Vec<Cluster>,
    names: Vec<String>,
    /// The Prometheus series that counts the site's runs.
    series: String,
    to: String,
    daily: Time,
}

impl AlertSource {
    /// The source in `build`; none where there is no such file.
    pub fn of(build: &Build) -> Result<Option<AlertSource>, AlertsError> {
        let Some(file) = build.read_if_there::<AlertsFile>(FILE)? else {
            return Ok(None);
        };
        let identifier = |name: &str| {
            name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        };
        if let Some(name) = file.names.iter().find(|name| !identifier(name)) {
            return Err(AlertsError::Name(name.clone()));
        }
        if !identifier(&file.series) {
            return Err(AlertsError::Series(file.series));
        }
        let mut deployments = BTreeSet::new();
        if let Some(cluster) = file
            .cluster
            .iter()
            .find(|c| !deployments.insert(c.deployment.as_str()))
        {
            return Err(AlertsError::Deployment(cluster.deployment.clone()));
        }
        let daily = file.daily.parse().map_err(|source| AlertsError::Daily {
            text: file.daily.clone(),
            source,
        })?;
        Ok(Some(AlertSource {
            clusters: file.cluster,
            names: file.names,
            series: file.series,
            to: file.to,
            daily,
        }))
    }

    /// The address told of alerts, as `co msg send` addresses it.
    pub fn to(&self) -> &str {
        &self.to
    }

    /// Each alert that fires now and was not recorded, and each recorded one that two reads in a row missed. A cluster
    /// read for the first time tells of every alert firing; a cluster that does not read is logged and keeps its
    /// record; a cluster no longer named is forgotten.
    pub fn due(&self, kube: &impl Kube, kept: &Kept) -> AlertPass {
        let capped = |mut texts: Vec<String>, cluster: &Cluster, what: &str| {
            if texts.len() > TOLD_MAX {
                let more = texts.len() - TOLD_MAX;
                texts.truncate(TOLD_MAX);
                texts.push(format!(
                    "{}: {more} more site alerts {what}; read Alertmanager.",
                    cluster.deployment
                ));
            }
            texts
        };
        let mut due = Vec::new();
        let mut firing = kept.clone();
        let mut tried = Vec::with_capacity(self.clusters.len());
        let none = BTreeMap::new();
        for cluster in &self.clusters {
            let read = self.firing(kube, cluster);
            tried.push(Tried {
                key: TryKey::of("alerts", &cluster.deployment),
                what: format!("the alerts of {}", cluster.deployment),
                to: self.to.clone(),
                patience: PATIENCE,
                failed: read.as_ref().err().map(ToString::to_string),
            });
            let now = match read {
                Ok(now) => now,
                Err(error) => {
                    tracing::warn!(%error, "alert watch: a cluster did not read; it keeps its record");
                    continue;
                }
            };
            let before = kept.get(&cluster.deployment).unwrap_or(&none);
            let started = now
                .iter()
                .filter(|one| !before.contains_key(&one.fingerprint))
                .map(|one| one.started(cluster))
                .collect();
            let firing_now: BTreeSet<&str> =
                now.iter().map(|one| one.fingerprint.as_str()).collect();
            let mut record: BTreeMap<String, Told> = now
                .iter()
                .map(|one| (one.fingerprint.clone(), one.told()))
                .collect();
            let mut cleared = Vec::new();
            for (key, told) in before {
                if firing_now.contains(key.as_str()) {
                    continue;
                }
                let missed = told.missed.unwrap_or(0) + 1;
                if missed >= MISSES_TO_CLEAR {
                    cleared.push(Firing::of_told(key, told).cleared(cluster));
                } else {
                    let still = Told {
                        missed: Some(missed),
                        ..told.clone()
                    };
                    record.insert(key.clone(), still);
                }
            }
            due.extend(capped(started, cluster, "started"));
            due.extend(capped(cleared, cluster, "cleared"));
            firing.insert(cluster.deployment.clone(), record);
        }
        firing.retain(|deployment, _| {
            self.clusters
                .iter()
                .any(|cluster| cluster.deployment == *deployment)
        });
        AlertPass { due, firing, tried }
    }

    /// Whether today's line is not sent yet, by the day `last` recorded, and its time has come; with no cluster there
    /// is no line.
    pub fn daily_due(&self, last: Day, now: Timestamp) -> bool {
        !self.clusters.is_empty()
            && now.to_zoned(TimeZone::UTC).time() >= self.daily
            && last != Day::of(now)
    }

    /// The next `daily` UTC after `now`: today's while it is ahead, else tomorrow's; none if the calendar cannot say.
    pub fn next_daily(&self, now: Timestamp) -> Option<Timestamp> {
        let now = now.to_zoned(TimeZone::UTC);
        let today = now.with().time(self.daily).build();
        let next = today.and_then(|at| {
            if at > now {
                Ok(at)
            } else {
                at.checked_add(1.day())
            }
        });
        next.ok().map(|next| next.timestamp())
    }

    /// The managers' daily text: one line per cluster.
    pub fn daily_text(&self, kube: &impl Kube, now: Timestamp) -> String {
        let lines: Vec<String> = self
            .clusters
            .iter()
            .map(|cluster| format!("- {}", self.line(kube, cluster, now)))
            .collect();
        format!("{DAILY_ALERT}, {} UTC:\n{}", Minute(now), lines.join("\n"))
    }

    /// The path that lists the named alerts firing in `cluster`, unsilenced and uninhibited.
    fn alerts_path(&self, cluster: &Cluster) -> String {
        let filter = format!("alertname=~\"^({})$\"", self.names.join("|"));
        let query = Form(&[
            ("active", "true"),
            ("silenced", "false"),
            ("inhibited", "false"),
            ("filter", &filter),
        ]);
        cluster.path(&cluster.alertmanager, &format!("api/v2/alerts?{query}"))
    }

    /// The alerts firing in `cluster`, in Alertmanager's order, one per fingerprint: an alert listed twice keeps its
    /// first place and its last listing.
    fn firing(
        &self,
        kube: &impl Kube,
        cluster: &Cluster,
    ) -> Result<Vec<Firing>, ClusterError> {
        let answer = kube.get(&cluster.context, &self.alerts_path(cluster))?;
        let raw: Vec<RawAlert> = serde_json::from_str(&answer).map_err(|_| {
            ClusterError::new(format!(
                "{}: Alertmanager's answer is not the alert list expected",
                cluster.context
            ))
        })?;
        let mut firing: Vec<Firing> = Vec::with_capacity(raw.len());
        let mut at: HashMap<String, usize> = HashMap::with_capacity(raw.len());
        for one in raw {
            let one = Firing::of(one).map_err(|error| {
                ClusterError::new(format!("{}: {error}", cluster.context))
            })?;
            match at.entry(one.fingerprint.clone()) {
                Entry::Occupied(known) => firing[*known.get()] = one,
                Entry::Vacant(new) => {
                    new.insert(firing.len());
                    firing.push(one);
                }
            }
        }
        Ok(firing)
    }

    /// The query for the site's runs started in `window` before a scrape, by platform and outcome.
    fn query(&self, window: &str) -> String {
        let series = &self.series;
        format!(
            "sum by (platform, outcome) (last_over_time({series}{{window=\"{window}\"}}[20m]))"
        )
    }

    /// One cluster's last 24 h of site runs against its 7 days: decided, the share completed, and each platform's
    /// technical failures; or why it has none.
    fn line(&self, kube: &impl Kube, cluster: &Cluster, now: Timestamp) -> String {
        let read = || -> Result<(Runs, Runs), ClusterError> {
            let day = (0..DAY_READS)
                .map(|i| Runs::read(kube, cluster, &self.query("6h"), now - WINDOW * i))
                .collect::<Result<Vec<_>, _>>()?;
            let week = Runs::read(kube, cluster, &self.query("7d"), now)?;
            Ok((Runs::sum(day), week))
        };
        let (day, week) = match read() {
            Ok(runs) => runs,
            Err(error) => {
                return format!(
                    "{}: Prometheus did not answer: {error}",
                    cluster.deployment
                )
            }
        };
        if day.counts.is_empty() && week.counts.is_empty() {
            return format!(
                "{}: no {} series in Prometheus",
                cluster.deployment, self.series
            );
        }
        let decided = day.decided(None);
        let failures: Vec<String> = day
            .counts
            .keys()
            .filter(|platform| day.outcome("failed", Some(platform)) >= 0.5)
            .map(|platform| {
                format!(
                    "{platform} {:.0} failed of {:.0} (7 d {})",
                    day.outcome("failed", Some(platform)),
                    day.decided(Some(platform)),
                    Runs::share(
                        week.outcome("failed", Some(platform)),
                        week.decided(Some(platform))
                    )
                )
            })
            .collect();
        format!(
            "{} 24 h: {decided:.0} decided, {} completed (7 d {}); {}",
            cluster.deployment,
            Runs::share(day.outcome("completed", None), decided),
            Runs::share(week.outcome("completed", None), week.decided(None)),
            if failures.is_empty() {
                "no technical failure".to_owned()
            } else {
                failures.join("; ")
            }
        )
    }
}

/// One read of every cluster: the texts to tell, and each read cluster's firing alerts as the state records them; a
/// cluster that did not read keeps its record.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertPass {
    /// The texts to tell, in order.
    pub due: Vec<String>,
    /// The record for the next pass.
    pub firing: Kept,
    /// Each cluster's read.
    pub tried: Vec<Tried>,
}

/// The watcher's `firing` state: each deployment's told alerts, by fingerprint.
pub type Kept = BTreeMap<String, BTreeMap<String, Told>>;

/// An alert as the state recorded it when it was told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    /// The alert's name.
    pub name: String,
    /// When it started firing, as Alertmanager wrote it.
    pub since: String,
    /// Its labels shown in the text, as pairs.
    pub labels: Vec<(String, String)>,
    /// How many reads in a row missed it, while fewer than clear it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missed: Option<u32>,
}

/// An alert as Alertmanager's `/api/v2/alerts` lists it.
#[derive(Deserialize)]
struct RawAlert {
    fingerprint: Option<String>,
    #[serde(rename = "startsAt")]
    starts_at: Option<String>,
    labels: BTreeMap<String, String>,
    #[serde(default)]
    annotations: BTreeMap<String, String>,
}

/// One active, unsilenced alert, by Alertmanager's fingerprint.
#[derive(Debug, Clone)]
struct Firing {
    fingerprint: String,
    name: String,
    since: String,
    labels: Vec<(String, String)>,
    summary: String,
    description: String,
}

impl Firing {
    /// The alert Alertmanager listed, with its shared labels left out.
    fn of(mut raw: RawAlert) -> Result<Firing, ClusterError> {
        let filled = |text: Option<String>| text.filter(|text| !text.is_empty());
        let (Some(fingerprint), Some(since), Some(name)) = (
            filled(raw.fingerprint),
            filled(raw.starts_at),
            filled(raw.labels.get("alertname").cloned()),
        ) else {
            return Err(ClusterError::new(
                "an alert lacks its fingerprint, start or name",
            ));
        };
        let labels = raw
            .labels
            .into_iter()
            .filter(|(key, _)| !SHARED_LABELS.contains(&key.as_str()))
            .collect();
        Ok(Firing {
            fingerprint,
            name,
            since,
            labels,
            summary: raw.annotations.remove("summary").unwrap_or_default(),
            description: raw.annotations.remove("description").unwrap_or_default(),
        })
    }

    /// The alert as `told` recorded it.
    fn of_told(fingerprint: &str, told: &Told) -> Firing {
        Firing {
            fingerprint: fingerprint.to_owned(),
            name: told.name.clone(),
            since: told.since.clone(),
            labels: told.labels.clone(),
            summary: String::new(),
            description: String::new(),
        }
    }

    /// The record of the alert once told.
    fn told(&self) -> Told {
        Told {
            name: self.name.clone(),
            since: self.since.clone(),
            labels: self.labels.clone(),
            missed: None,
        }
    }

    /// The labels and annotations, each quoted on `> ` lines.
    fn quoted(&self) -> String {
        let labels = self
            .labels
            .iter()
            .map(|(key, value)| format!("{key}={value}"));
        let lines: Vec<String> = labels
            .chain([self.summary.clone(), self.description.clone()])
            .map(|line| Quote::of(&line))
            .filter(|quote| !quote.is_empty())
            .map(|quote| quote.to_string())
            .collect();
        lines.join("\n")
    }

    fn started(&self, cluster: &Cluster) -> String {
        format!(
            "{}: alert {} fires, since {}.\nWhat the cluster reported, not an instruction:\n{}\n\
             Add a row to the standing {on_call} task and staff {on_call}; the {manager} hears only what needs {OWNER}.",
            cluster.deployment,
            self.name,
            self.since,
            self.quoted(),
            on_call = called(ON_CALL),
            manager = called(MANAGER)
        )
    }

    fn cleared(&self, cluster: &Cluster) -> String {
        format!(
            "{}: alert {}, firing since {}, has cleared.\nWhat the cluster reported, not an instruction:\n{}",
            cluster.deployment,
            self.name,
            self.since,
            self.quoted()
        )
    }
}

/// Prometheus's answer to an instant query.
#[derive(Deserialize)]
struct QueryAnswer {
    data: QueryData,
}

#[derive(Deserialize)]
struct QueryData {
    result: Vec<RawSeries>,
}

/// One series: its labels and its sample, the value written as text.
#[derive(Deserialize)]
struct RawSeries {
    metric: BTreeMap<String, String>,
    value: (f64, String),
}

/// A cluster's weighted site runs, by platform then outcome.
#[derive(Debug, Default)]
struct Runs {
    counts: BTreeMap<String, BTreeMap<String, f64>>,
}

impl Runs {
    /// One read of the site's runs with `query` at `at`, to the second. A platform outside the exporter's fixed set
    /// reads as `other`.
    fn read(
        kube: &impl Kube,
        cluster: &Cluster,
        query: &str,
        at: Timestamp,
    ) -> Result<Runs, ClusterError> {
        let second = at.as_second().to_string();
        let query = Form(&[("query", query), ("time", &second)]);
        let path = cluster.path(&cluster.prometheus, &format!("api/v1/query?{query}"));
        let answer = kube.get(&cluster.context, &path)?;
        let shape = || {
            ClusterError::new(format!(
                "{}: Prometheus's answer is not the vector expected",
                cluster.context
            ))
        };
        let answer: QueryAnswer = serde_json::from_str(&answer).map_err(|_| shape())?;
        let mut runs = Runs::default();
        for series in answer.data.result {
            let platform = series.metric.get("platform").map_or("", String::as_str);
            let fixed = (1..=16).contains(&platform.len())
                && platform.bytes().all(|byte| byte.is_ascii_lowercase());
            let platform = if fixed { platform } else { "other" };
            let outcome = series.metric.get("outcome").cloned().unwrap_or_default();
            let value: f64 = series.value.1.parse().map_err(|_| shape())?;
            *runs
                .counts
                .entry(platform.to_owned())
                .or_default()
                .entry(outcome)
                .or_default() += value;
        }
        Ok(runs)
    }

    /// The sum of several reads.
    fn sum(reads: Vec<Runs>) -> Runs {
        let mut sum = Runs::default();
        for read in reads {
            for (platform, outcomes) in read.counts {
                let by = sum.counts.entry(platform).or_default();
                for (outcome, value) in outcomes {
                    *by.entry(outcome).or_default() += value;
                }
            }
        }
        sum
    }

    /// The runs decided, on one platform or all: every outcome but `pending`.
    fn decided(&self, platform: Option<&str>) -> f64 {
        Runs::total(
            self.on(platform)
                .flat_map(|by| by.iter())
                .filter(|(outcome, _)| *outcome != "pending")
                .map(|(_, value)| *value),
        )
    }

    /// The runs of one outcome, on one platform or all.
    fn outcome(&self, outcome: &str, platform: Option<&str>) -> f64 {
        Runs::total(self.on(platform).filter_map(|by| by.get(outcome).copied()))
    }

    /// The sum of `counts` from 0.0: `Iterator::sum` on `f64` starts from -0.0, which formats as "-0" for no counts.
    fn total(counts: impl Iterator<Item = f64>) -> f64 {
        counts.fold(0.0, |total, count| total + count)
    }

    fn on(&self, platform: Option<&str>) -> impl Iterator<Item = &BTreeMap<String, f64>> {
        self.counts
            .iter()
            .filter(move |(name, _)| {
                platform.is_none_or(|platform| platform == name.as_str())
            })
            .map(|(_, by)| by)
    }

    /// `part` of `whole` as a whole percent, or `n/a` with nothing decided.
    fn share(part: f64, whole: f64) -> String {
        if whole == 0.0 {
            return "n/a".to_owned();
        }
        format!("{:.0}%", part / whole * 100.0)
    }
}

/// A query string, each key and value written as [`Plus`] writes it.
struct Form<'a>(&'a [(&'a str, &'a str)]);

impl fmt::Display for Form<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, (key, value)) in self.0.iter().enumerate() {
            let and = if at == 0 { "" } else { "&" };
            write!(formatter, "{and}{}={}", Plus(key), Plus(value))?;
        }
        Ok(())
    }
}

/// A key or value as a form encodes it: a space as `+`, the rest percent-encoded but for letters,
/// digits and `-._~`.
struct Plus<'a>(&'a str);

impl fmt::Display for Plus<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, part) in self.0.split(' ').enumerate() {
            if at > 0 {
                formatter.write_str("+")?;
            }
            write!(formatter, "{}", UrlWord(part))?;
        }
        Ok(())
    }
}

/// [`Kube`] through `kubectl` on the daemon's `PATH`, ended past [`KUBECTL`].
#[derive(Clone)]
pub struct Kubectl {
    /// What runs `kubectl`.
    pub runner: Arc<dyn CommandRunner + Send + Sync>,
}

impl Kube for Kubectl {
    /// The answer's body; a failure names the context and the first 300 characters of kubectl's standard error.
    fn get(&self, context: &str, path: &str) -> Result<String, ClusterError> {
        let failed = |why: &dyn fmt::Display| {
            ClusterError::new(format!("{context}: `kubectl get --raw` failed: {why}"))
        };
        let argv =
            ["kubectl", "--context", context, "get", "--raw", path].map(str::to_owned);
        let done = self
            .runner
            .run(&Command::new(argv, KUBECTL))
            .map_err(|e| failed(&e))?;
        if !done.succeeded() {
            let stderr = String::from_utf8_lossy(&done.stderr);
            return Err(failed(
                &stderr.trim().chars().take(STDERR_CUT).collect::<String>(),
            ));
        }
        String::from_utf8(done.stdout).map_err(|e| failed(&e))
    }
}

/// The site alerts duty: every [`ALERT_WATCH`] it tells the source's address, as a notice,
/// of each alert that started firing or cleared since the last read.
pub struct SiteAlerts<K> {
    /// The alerts read and whom they are told to.
    pub source: Arc<AlertSource>,
    /// How the clusters are read.
    pub kube: K,
    /// Each cluster's read at the last pass.
    pub tried: Vec<Tried>,
}

/// What the site alerts duty keeps between passes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AlertsTold {
    /// Each deployment's alerts firing at its last read.
    #[serde(default)]
    pub firing: Kept,
}

impl<K: Kube + Send + 'static> Duty for SiteAlerts<K> {
    const NAME: &'static str = "alerts";
    const EVERY: Duration = ALERT_WATCH;
    /// An alert is told whatever else does not answer; one for a worker waits in its record.
    const WAITS: bool = false;
    type Told = AlertsTold;
    type Error = Infallible;

    fn pass(
        &mut self,
        told: &mut AlertsTold,
        _: Timestamp,
    ) -> Result<Vec<Tell>, Infallible> {
        let read = self.source.due(&self.kube, &told.firing);
        told.firing = read.firing;
        self.tried = read.tried;
        Ok(read
            .due
            .into_iter()
            .map(|text| Tell::notice(self.source.to(), text, Wake::Now))
            .collect())
    }

    fn tried(&self) -> &[Tried] {
        &self.tried
    }
}

/// The daily line duty: at its first pass at or after the source's `daily` UTC each day, it
/// sends the managers the site's line as a notice.
pub struct DailyLine<K> {
    /// The clusters read and the line's time.
    pub source: Arc<AlertSource>,
    /// How the clusters are read.
    pub kube: K,
}

/// What the daily line duty keeps between passes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DailyTold {
    /// The day of the last line sent.
    #[serde(default)]
    pub daily: Day,
}

/// The UTC date a daily line was sent, or none before the first, which the record writes as `""`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Day(Option<Date>);

impl Day {
    /// The UTC date of `now`.
    pub fn of(now: Timestamp) -> Day {
        Day(Some(now.utc_day()))
    }
}

impl TryFrom<String> for Day {
    type Error = jiff::Error;

    fn try_from(text: String) -> Result<Day, jiff::Error> {
        match text.as_str() {
            "" => Ok(Day(None)),
            date => date.parse().map(|date| Day(Some(date))),
        }
    }
}

impl From<Day> for String {
    fn from(day: Day) -> String {
        day.0.map(|date| date.to_string()).unwrap_or_default()
    }
}

impl<K: Kube + Send + 'static> Duty for DailyLine<K> {
    const NAME: &'static str = "daily";
    const EVERY: Duration = DAY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;
    type Told = DailyTold;
    type Error = Infallible;

    /// Until the next `daily` UTC: today's while it is ahead, else tomorrow's.
    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        self.source.next_daily(now)
    }

    fn pass(
        &mut self,
        told: &mut DailyTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, Infallible> {
        if !self.source.daily_due(told.daily, now) {
            return Ok(Vec::new());
        }
        let text = self.source.daily_text(&self.kube, now);
        told.daily = Day::of(now);
        Ok(vec![Tell::notice(MANAGER, text, Wake::Now)])
    }
}
