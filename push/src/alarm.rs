//! Tells the operator that the device clock needs attention. Posts keep
//! arriving with the corrected time meanwhile.
use super::*;
use std::time::Duration;
use tokio::time::Instant;

const WRONG_MS: u64 = 5_000;
const FIXED_MS: u64 = 2_000;
const REPEAT: u64 = 24 * 60 * 60;
const UNKNOWN: Duration = Duration::from_secs(60 * 60);

pub(super) struct Alarm {
    count: u32,
    behind: bool,
    measured: Instant,
    reported: bool,
}
impl Alarm {
    pub fn new(start: Instant) -> Self {
        Self {
            count: 0,
            behind: false,
            measured: start,
            reported: false,
        }
    }
    /// Returns the line to log. What was already sent is kept in the database,
    /// so a restart does not repeat it.
    pub fn measured(
        &mut self,
        app: &App,
        admin: Option<&str>,
        offset: i64,
        at: Instant,
    ) -> rusqlite::Result<Option<String>> {
        self.measured = at;
        self.reported = false;
        let size = offset.unsigned_abs();
        let behind = offset > 0;
        let line = format!("clock offset {:+.1}s", offset as f64 / 1000.0);
        if size < WRONG_MS {
            self.count = 0;
            if size >= FIXED_MS {
                return Ok(None);
            }
            let notice = delivery::Preview::Notice(
                "通知サーバーの時計のずれが直りました".into(),
                "The notification server's clock is correct again".into(),
            );
            let sent = app.announce(admin, notice, |tx| {
                Ok(tx.execute("DELETE FROM clock_alert", [])? > 0)
            });
            return Ok(sent?.then_some(line));
        }
        self.count = if self.behind == behind {
            self.count.saturating_add(1)
        } else {
            1
        };
        self.behind = behind;
        if self.count < 2 {
            return Ok(None);
        }
        let seconds = (size + 500) / 1000;
        let (ja, en) = if behind {
            ("遅れています", "behind")
        } else {
            ("進んでいます", "ahead")
        };
        let notice = delivery::Preview::Notice(
            format!("通知サーバーの時計が約 {seconds} 秒{ja}"),
            format!("The notification server's clock is about {seconds} seconds {en}"),
        );
        let now = app.clock.now();
        let sent = app.announce(admin, notice, |tx| {
            // One row: a different direction is a new problem, the same one waits a day.
            Ok(tx.execute(
                "INSERT INTO clock_alert VALUES(1,?1,?2) ON CONFLICT(one) DO UPDATE SET behind=?1,at=?2 WHERE behind<>?1 OR abs(?2-at)>=?3",
                params![behind, now, REPEAT],
            )? > 0)
        });
        Ok(sent?.then_some(line))
    }
    pub fn failed(&mut self, at: Instant) -> Option<String> {
        if self.reported || at.duration_since(self.measured) < UNKNOWN {
            return None;
        }
        self.reported = true;
        Some("clock offset unknown for an hour".into())
    }
}
impl App {
    /// Queues one notice for every installation of the operator when `record`
    /// says that it is due. Unread counts are left alone.
    fn announce(
        &self,
        admin: Option<&str>,
        notice: delivery::Preview,
        record: impl FnOnce(&rusqlite::Transaction<'_>) -> rusqlite::Result<bool>,
    ) -> rusqlite::Result<bool> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction()?;
        if !record(&tx)? {
            return Ok(false);
        }
        let devices = tx
            .prepare("SELECT key,revision FROM device WHERE owner=?")?
            .query_map([admin.unwrap_or_default()], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
        // A full queue rolls the record back; the next measurement tries again.
        let Ok(slots) = self.queue.try_reserve_many(devices.len()) else {
            return Ok(false);
        };
        tx.commit()?;
        for (slot, (key, revision)) in slots.zip(devices) {
            slot.send(delivery::Job {
                key,
                revision,
                event: String::new(),
                channel: None,
                reactor: None,
                media: None,
                preview: notice.clone(),
                received: 0,
                verification: None,
            });
        }
        Ok(true)
    }
}
