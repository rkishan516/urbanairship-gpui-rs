/// The screen the user is looking at.
#[derive(Debug, Default)]
pub(crate) enum Screen {
    #[default]
    None,
    Viewing {
        name: String,
        since_ms: i64,
    },
    /// The application went to the background while showing this screen.
    Suspended {
        name: String,
    },
}

/// A finished stay on a screen.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Visit {
    pub name: String,
    pub entered_ms: i64,
    pub exited_ms: i64,
}

impl Screen {
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::None => None,
            Self::Viewing { name, .. } | Self::Suspended { name } => Some(name),
        }
    }

    /// Moves to `name`, or to no screen, and returns the visit that ended.
    pub fn show(&mut self, name: Option<String>, now_ms: i64) -> Option<Visit> {
        let next = match name {
            Some(name) => Self::Viewing {
                name,
                since_ms: now_ms,
            },
            None => Self::None,
        };
        std::mem::replace(self, next).end(now_ms)
    }

    pub fn suspend(&mut self, now_ms: i64) -> Option<Visit> {
        if !matches!(self, Self::Viewing { .. }) {
            return None;
        }
        let visit = self.show(None, now_ms)?;
        *self = Self::Suspended {
            name: visit.name.clone(),
        };
        Some(visit)
    }

    pub fn resume(&mut self, now_ms: i64) {
        if let Self::Suspended { name } = self {
            *self = Self::Viewing {
                name: std::mem::take(name),
                since_ms: now_ms,
            };
        }
    }

    /// Counts the current visit from now on.
    pub fn restart(&mut self, now_ms: i64) {
        if let Self::Viewing { since_ms, .. } = self {
            *since_ms = now_ms;
        }
    }

    fn end(self, now_ms: i64) -> Option<Visit> {
        match self {
            Self::Viewing { name, since_ms } => Some(Visit {
                name,
                entered_ms: since_ms,
                exited_ms: now_ms.max(since_ms),
            }),
            Self::None | Self::Suspended { .. } => None,
        }
    }
}
