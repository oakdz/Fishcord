// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Shared state for the whole proxy: config (reloaded live), account knowledge, plugins, TLS.

use crate::ca::Authority;
use crate::config::{Config, Paths};
use crate::net::Dialer;
use crate::plugins::{self, Cx, Dispatch, Plugin, Reply, Request, Response};
use crate::state::Account;
use crate::val::Val;
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::hash::BuildHasher;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, SystemTime};
use tokio::sync::watch;

/// The config with the plugins it switches on, worked out once per change instead of per message.
struct Live {
    cfg: Arc<Config>,
    /// Indices into `App::plugins`, in running order.
    on: Vec<usize>,
}

impl Live {
    fn new(cfg: Config, plugins: &[Box<dyn Plugin>]) -> Arc<Live> {
        let on = plugins
            .iter()
            .enumerate()
            .filter(|(_, p)| cfg.plugins.enabled(p.info().id) == Some(true))
            .map(|(i, _)| i)
            .collect();
        Arc::new(Live {
            cfg: Arc::new(cfg),
            on,
        })
    }
}

/// What Fishcord knows about a signed-in account, shared by its gateway and API connections.
pub type AccountRef = Arc<Mutex<Account>>;

/// A plugin that panicked must not take the whole proxy down with a poisoned lock.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Accounts by (hashed) token, so two clients signed in to different accounts don't mix.
#[derive(Default)]
struct Accounts {
    by_token: HashMap<u64, AccountRef>,
    latest: AccountRef,
    hasher: std::hash::RandomState,
}

pub struct App {
    pub paths: Paths,
    live: RwLock<Arc<Live>>,
    accounts: Mutex<Accounts>,
    pub plugins: Vec<Box<dyn Plugin>>,
    pub ca: Arc<Authority>,
    pub server_tls: Arc<rustls::ServerConfig>,
    pub upstream: Dialer,
    /// Bumped on every config reload.
    pub reloads: watch::Sender<u64>,
    /// Re-encode every gateway payload even when no plugin changed it (self-test).
    pub force_encode: bool,
    pub stats: Stats,
    /// Another Fishcord (`fishcord stop`, the window) asked this one to quit.
    pub quit: tokio::sync::Notify,
}

#[derive(Default)]
pub struct Stats {
    pub decoded: std::sync::atomic::AtomicU64,
    pub undecodable: std::sync::atomic::AtomicU64,
    /// Open gateway connections: Discord is running and signed in through Fishcord.
    pub gateways: std::sync::atomic::AtomicUsize,
    /// The last client to connect refused the local CA.
    pub untrusted: std::sync::atomic::AtomicBool,
}

impl App {
    pub fn new(paths: Paths, cfg: Config, force_encode: bool) -> Result<Arc<App>> {
        Self::with_upstream(paths, cfg, force_encode, Dialer::new(None))
    }

    pub fn with_upstream(
        paths: Paths,
        cfg: Config,
        force_encode: bool,
        upstream: Dialer,
    ) -> Result<Arc<App>> {
        let ca = Arc::new(Authority::load_or_create(&paths.data)?);
        ca.write_bundle(&paths.ca_bundle())?;
        let server_tls = ca.server_config();
        let plugins = plugins::all();
        Ok(Arc::new(App {
            paths,
            live: RwLock::new(Live::new(cfg, &plugins)),
            accounts: Mutex::default(),
            plugins,
            ca,
            server_tls,
            upstream,
            reloads: watch::channel(0).0,
            force_encode,
            stats: Stats::default(),
            quit: tokio::sync::Notify::new(),
        }))
    }

    // ---- config ----------------------------------------------------------------------------------

    fn live(&self) -> Arc<Live> {
        self.live
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn cfg(&self) -> Arc<Config> {
        self.live().cfg.clone()
    }

    pub fn set_cfg(&self, cfg: Config) {
        *self.live.write().unwrap_or_else(PoisonError::into_inner) = Live::new(cfg, &self.plugins);
        self.reloads.send_modify(|n| *n += 1);
    }

    /// Toggle (or set) a plugin at runtime: update the live config, save it to disk and notify
    /// gateway connections. Used by the in-client settings page.
    pub fn set_plugin_enabled(&self, name: &str, on: Option<bool>) -> Result<bool> {
        // Start from the file: the window or CLI may have saved something the reloader hasn't seen yet.
        let mut cfg = Config::load(&self.paths.config).unwrap_or_else(|_| (*self.cfg()).clone());
        let current = cfg
            .plugin_enabled(name)
            .with_context(|| format!("no plugin named {name}"))?;
        let value = on.unwrap_or(!current);
        cfg.set_plugin(name, value)?;
        cfg.save(&self.paths.config)?;
        self.set_cfg(cfg);
        Ok(value)
    }

    /// Re-read config.toml whenever it changes (checked every 2 s).
    pub fn spawn_reloader(self: &Arc<Self>) {
        // Hold the app weakly, or a stopped proxy would keep reloading for ever.
        let weak = Arc::downgrade(self);
        let path = self.paths.config.clone();
        tokio::spawn(async move {
            let mtime = || -> Option<SystemTime> { std::fs::metadata(&path).ok()?.modified().ok() };
            let mut last = mtime();
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let Some(app) = weak.upgrade() else { return };
                let now = mtime();
                if now == last {
                    continue;
                }
                last = now;
                match Config::load(&path) {
                    Ok(c) if c == *app.cfg() => {}
                    Ok(c) => {
                        app.set_cfg(c);
                        tracing::info!("config reloaded");
                    }
                    Err(e) => tracing::warn!("config not reloaded: {e:#}"),
                }
            }
        });
    }

    // ---- accounts --------------------------------------------------------------------------------

    /// The account a gateway connection signs in to.
    pub fn sign_in(&self, token: &str) -> AccountRef {
        let mut a = lock(&self.accounts);
        let key = a.hasher.hash_one(token);
        let account = a.by_token.entry(key).or_default().clone();
        a.latest = account.clone();
        account
    }

    /// The account an API request belongs to. An unknown token means the client writes it
    /// differently there, so assume the most recent sign-in.
    pub fn account_for(&self, token: Option<&str>) -> AccountRef {
        let a = lock(&self.accounts);
        token
            .and_then(|t| a.by_token.get(&a.hasher.hash_one(t)))
            .unwrap_or(&a.latest)
            .clone()
    }

    pub fn latest_account(&self) -> AccountRef {
        self.account_for(None)
    }

    // ---- plugins ---------------------------------------------------------------------------------

    fn active<'a>(&'a self, live: &'a Live) -> impl Iterator<Item = &'a dyn Plugin> {
        live.on.iter().map(|i| self.plugins[*i].as_ref())
    }

    pub fn active_ids(&self) -> Vec<&'static str> {
        self.active(&self.live()).map(|p| p.info().id).collect()
    }

    /// Run `f` for each active plugin until it returns false.
    fn each(&self, account: &AccountRef, mut f: impl FnMut(&dyn Plugin, &mut Cx) -> bool) {
        let live = self.live();
        let mut account = lock(account);
        let mut cx = Cx {
            cfg: &live.cfg,
            account: &mut account,
            paths: &self.paths,
        };
        for p in self.active(&live) {
            if !f(p, &mut cx) {
                break;
            }
        }
    }

    pub fn wants_request(&self, method: &str, route: &str) -> bool {
        let live = self.live();
        self.active(&live)
            .any(|p| plugins::wants_request(p, method, route))
    }

    pub fn wants_response(&self, method: &str, route: &str) -> bool {
        let live = self.live();
        self.active(&live)
            .any(|p| plugins::wants_response(p, method, route))
    }

    pub fn on_request(&self, account: &AccountRef, req: &mut Request) -> Option<Reply> {
        lock(account).record_request(&req.method, &req.route, req.body.as_ref());
        let mut reply = None;
        for hook in [plugins::request, plugins::before_sending] {
            self.each(account, |p, cx| {
                reply = hook(p, cx, req);
                if reply.is_some() {
                    let id = p.info().id;
                    tracing::debug!("{id}: answered {} {} locally", req.method, req.route);
                }
                reply.is_none()
            });
            if reply.is_some() {
                break;
            }
        }
        reply
    }

    pub fn on_response(&self, account: &AccountRef, req: &Request, res: &mut Response) {
        self.each(account, |p, cx| {
            plugins::response(p, cx, req, res);
            true
        });
    }

    pub fn on_dispatch(&self, account: &AccountRef, payload: Val) -> Dispatch {
        if payload.op() == Some(0)
            && let (Some(t), Some(d)) = (payload.str_at(&["t"]), payload.get("d"))
        {
            lock(account).track(t, d);
        }
        let mut d = Dispatch {
            payload,
            extra: Vec::new(),
            changed: false,
            drop: false,
        };
        self.each(account, |p, cx| {
            plugins::dispatch(p, cx, &mut d);
            !d.drop
        });
        d
    }

    pub fn on_send(&self, account: &AccountRef, payload: &mut Val) -> bool {
        if payload.op() == Some(4) {
            let channel = payload.at(&["d", "channel_id"]);
            lock(account).in_voice = channel.is_some_and(|c| *c != Val::Null);
        }
        let mut changed = false;
        self.each(account, |p, cx| {
            changed |= p.on_send(cx, payload);
            true
        });
        changed
    }
}
