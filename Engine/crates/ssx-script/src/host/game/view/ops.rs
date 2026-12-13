use std::sync::Arc;
use std::time::Duration;

use ssx_content::live::LiveId;

use super::*;

impl Views {
    fn next_serial(&mut self) -> u64 {
        self.serial += 1;
        self.dirty = true;
        self.serial
    }

    pub fn open(&mut self, package: &str, spec: ViewSpec, now: Duration) -> Result<LiveId, String> {
        let spec = spec.checked()?;
        if self.views.len() >= MAX_VIEWS {
            return Err(format!("{MAX_VIEWS} model views are open; at most {MAX_VIEWS} at once over all packages"));
        }
        let p = self.packages.entry(package.to_string()).or_default();
        if !fits(&mut p.opens, now, OPENS_PER_SECOND) {
            return Err(format!("a package opens at most {OPENS_PER_SECOND} model views in a second"));
        }
        let n = p.last.checked_add(1).ok_or("the package has opened all the view numbers there are")?;
        let id = LiveId::view(package, n).map_err(|e| e.to_string())?;
        p.last = n;
        p.opens.push_back(now);
        let version = self.next_serial();
        self.views.insert((package.to_string(), n), OpenView { version, shown: version, spec });
        Ok(id)
    }

    pub fn spec(&self, package: &str, n: u32) -> Option<&ViewSpec> {
        self.views.get(&(package.to_string(), n)).map(|o| &o.spec)
    }

    pub fn set(&mut self, package: &str, n: u32, spec: ViewSpec) -> Result<(), String> {
        let spec = spec.checked()?;
        let key = (package.to_string(), n);
        let Some(old) = self.views.get(&key) else { return Err("the view is closed".into()) };
        if old.spec != spec {
            let turned = ViewSpec { orbit: spec.orbit, ..old.spec.clone() } == spec;
            let shown = old.shown;
            let version = self.next_serial();
            let shown = if turned { shown } else { version };
            self.views.insert(key, OpenView { version, shown, spec });
        }
        Ok(())
    }

    pub fn close(&mut self, package: &str, n: u32) -> bool {
        let gone = self.views.remove(&(package.to_string(), n)).is_some();
        self.dirty |= gone;
        gone
    }

    pub fn render(
        &mut self,
        package: &str,
        name: &str,
        spec: ViewSpec,
        size: [u32; 2],
        now: Duration,
        frame: &ViewsFrame,
    ) -> Result<LiveId, String> {
        let spec = spec.checked()?;
        if size.iter().any(|s| *s == 0 || *s > MAX_RENDER_SIDE) {
            return Err(format!("a render of {} × {} pixels (1 to {MAX_RENDER_SIDE} a side)", size[0], size[1]));
        }
        let id = LiveId::generated(package, name).map_err(|e| e.to_string())?;
        let source = Source::Render { spec, size };
        let mine = || self.images.iter().filter(|((p, _), _)| p == package);
        let pending = mine()
            .filter(|((p, n), (serial, s))| {
                matches!(s, Source::Render { .. })
                    && frame.images.get(&(p.clone(), n.clone())).is_none_or(|(done, _)| done != serial)
            })
            .count();
        if pending >= MAX_PENDING_RENDERS {
            return Err(format!("{pending} renders are not done; a package has at most {MAX_PENDING_RENDERS}"));
        }
        self.room(package, name, source.bytes())?;
        let key = (package.to_string(), name.to_string());
        let p = self.packages.entry(package.to_string()).or_default();
        if !fits(&mut p.renders, now, RENDERS_PER_SECOND) {
            return Err(format!("a package starts at most {RENDERS_PER_SECOND} renders in a second"));
        }
        p.renders.push_back(now);
        let serial = self.next_serial();
        self.images.insert(key, (serial, source));
        Ok(id)
    }

    fn room(&self, package: &str, name: &str, bytes: u64) -> Result<(), String> {
        let mine = || self.images.iter().filter(|((p, _), _)| p == package);
        let held: u64 = mine().filter(|((_, n), _)| n != name).map(|(_, (_, s))| s.bytes()).sum();
        if held + bytes > MAX_GENERATED_BYTES {
            return Err(format!(
                "the package's images would hold {} bytes (at most {MAX_GENERATED_BYTES})",
                held + bytes
            ));
        }
        if !self.images.contains_key(&(package.to_string(), name.to_string())) && mine().count() >= MAX_GENERATED {
            return Err(format!("a package has at most {MAX_GENERATED} generated images"));
        }
        Ok(())
    }

    pub fn check_publish(
        &mut self,
        package: &str,
        name: &str,
        size: [u32; 2],
        now: Duration,
    ) -> Result<LiveId, String> {
        if size.iter().any(|s| *s == 0 || *s > MAX_PIXELS_SIDE) {
            return Err(format!("an image of {} × {} pixels (1 to {MAX_PIXELS_SIDE} a side)", size[0], size[1]));
        }
        let id = LiveId::generated(package, name).map_err(|e| e.to_string())?;
        let bytes = rgba_bytes(size);
        self.room(package, name, bytes)?;
        let p = self.packages.entry(package.to_string()).or_default();
        while p.publishes.front().is_some_and(|(t, _)| now.saturating_sub(*t) >= Duration::from_secs(1)) {
            p.publishes.pop_front();
        }
        if p.publishes.len() >= PUBLISHES_PER_SECOND {
            return Err(format!("a package publishes at most {PUBLISHES_PER_SECOND} images a second"));
        }
        let recent: u64 = p.publishes.iter().map(|(_, b)| b).sum();
        if recent + bytes > PUBLISHED_BYTES_PER_SECOND {
            return Err(format!(
                "a package publishes at most {PUBLISHED_BYTES_PER_SECOND} bytes of images a second ({recent} in the \
                 last second, this one {bytes})"
            ));
        }
        Ok(id)
    }

    pub fn publish(
        &mut self,
        package: &str,
        name: &str,
        size: [u32; 2],
        rgba: Vec<u8>,
        now: Duration,
    ) -> Result<LiveId, String> {
        let id = self.check_publish(package, name, size, now)?;
        let bytes = rgba_bytes(size);
        if rgba.len() as u64 != bytes {
            return Err(format!("{} bytes for {} × {} RGBA ({bytes})", rgba.len(), size[0], size[1]));
        }
        self.packages.entry(package.to_string()).or_default().publishes.push_back((now, bytes));
        let serial = self.next_serial();
        let source = Source::Pixels { size, rgba: Rgba(Arc::new(rgba)) };
        self.images.insert((package.to_string(), name.to_string()), (serial, source));
        Ok(id)
    }

    pub fn remove_image(&mut self, package: &str, name: &str) -> bool {
        let gone = self.images.remove(&(package.to_string(), name.to_string())).is_some();
        self.dirty |= gone;
        gone
    }

    pub fn exists(&self, id: &LiveId) -> bool {
        match id {
            LiveId::View { package, n } => self.views.contains_key(&(package.clone(), *n)),
            LiveId::Generated { package, name } => self.images.contains_key(&(package.clone(), name.clone())),
            LiveId::User { package, .. } => self.user_images.contains(package),
        }
    }

    pub fn set_user_images(&mut self, package: &str, may: bool) {
        let changed = if may { self.user_images.insert(package.to_string()) } else { self.user_images.remove(package) };
        self.dirty |= changed;
    }

    pub fn state(&self, id: &LiveId, frame: &ViewsFrame) -> (&'static str, Option<String>) {
        match id {
            LiveId::View { package, n } => {
                let key = (package.clone(), *n);
                let Some(o) = self.views.get(&key) else { return ("closed", None) };
                match frame.views.get(&key) {
                    Some((v, ViewReport::Shown)) if *v >= o.shown => ("shown", None),
                    Some((v, ViewReport::Failed(why))) if *v >= o.shown => ("failed", Some(why.clone())),
                    _ => ("loading", None),
                }
            }
            LiveId::Generated { package, name } => {
                let key = (package.clone(), name.clone());
                let Some((serial, _)) = self.images.get(&key) else { return ("none", None) };
                match frame.images.get(&key) {
                    Some((s, Ok(_))) if s == serial => ("ready", None),
                    Some((s, Err(why))) if s == serial => ("failed", Some(why.clone())),
                    _ => ("loading", None),
                }
            }
            LiveId::User { package, kind, name } if self.user_images.contains(package) => {
                match frame.users.get(&(package.clone(), *kind, name.clone())) {
                    Some(UserImageReport::Ready(_)) => ("ready", None),
                    Some(UserImageReport::Failed(why)) => ("failed", Some(why.clone())),
                    Some(UserImageReport::Loading) => ("loading", None),
                    None => ("none", None),
                }
            }
            LiveId::User { .. } => ("none", None),
        }
    }

    pub fn package_stopped(&mut self, package: &str) {
        let (views, images) = (self.views.len(), self.images.len());
        self.views.retain(|(p, _), _| p != package);
        self.images.retain(|(p, _), _| p != package);
        self.packages.remove(package);
        let users = self.user_images.remove(package);
        self.dirty |= views != self.views.len() || images != self.images.len() || users;
    }

    pub fn sync(&mut self) -> Arc<ViewSync> {
        if std::mem::take(&mut self.dirty) {
            let views = self.views.iter().map(|((package, n), o)| WantedView {
                package: package.clone(),
                n: *n,
                version: o.version,
                spec: o.spec.clone(),
            });
            let images = self.images.iter().map(|((package, name), (serial, source))| WantedImage {
                package: package.clone(),
                name: name.clone(),
                serial: *serial,
                source: source.clone(),
            });
            let user_images = self.user_images.iter().cloned().collect();
            self.sync = Arc::new(ViewSync { views: views.collect(), images: images.collect(), user_images });
        }
        self.sync.clone()
    }
}
