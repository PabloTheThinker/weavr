//! CPU usage from /proc (system-wide and for this process).

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CpuTimes {
    pub busy: u64,
    pub total: u64,
}

/// Parse the aggregate "cpu " line of /proc/stat.
pub fn parse_proc_stat(s: &str) -> Option<CpuTimes> {
    let line = s.lines().find(|l| l.starts_with("cpu "))?;
    let v: Vec<u64> = line.split_whitespace().skip(1).filter_map(|x| x.parse().ok()).collect();
    if v.len() < 4 {
        return None;
    }
    let idle = v[3] + v.get(4).copied().unwrap_or(0); // idle + iowait
    let total: u64 = v.iter().take(8).sum(); // exclude guest columns (already in user)
    Some(CpuTimes { busy: total - idle, total })
}

/// utime + stime (clock ticks) from /proc/self/stat. The comm field may
/// contain spaces, so split after the closing parenthesis.
pub fn parse_self_stat(s: &str) -> Option<u64> {
    let rest = &s[s.rfind(')')? + 1..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    // after ')' : state(0) ppid(1) ... utime is field 14 overall -> index 11 here
    let utime: u64 = f.get(11)?.parse().ok()?;
    let stime: u64 = f.get(12)?.parse().ok()?;
    Some(utime + stime)
}

#[derive(Debug, Default)]
pub struct CpuSampler {
    last_sys: Option<CpuTimes>,
    last_proc: Option<u64>,
    /// System-wide busy %, 0..100.
    pub system: f32,
    /// This process as % of the whole machine, 0..100.
    pub process: f32,
}

impl CpuSampler {
    pub fn sample(&mut self) {
        let sys = std::fs::read_to_string("/proc/stat").ok().and_then(|s| parse_proc_stat(&s));
        let proc_ = std::fs::read_to_string("/proc/self/stat").ok().and_then(|s| parse_self_stat(&s));
        self.update(sys, proc_);
    }

    pub fn update(&mut self, sys: Option<CpuTimes>, proc_: Option<u64>) {
        if let (Some(now), Some(prev)) = (sys, self.last_sys) {
            let dt = now.total.saturating_sub(prev.total);
            if dt > 0 {
                self.system = now.busy.saturating_sub(prev.busy) as f32 * 100.0 / dt as f32;
                if let (Some(p), Some(pp)) = (proc_, self.last_proc) {
                    self.process = (p.saturating_sub(pp) as f32 * 100.0 / dt as f32).min(100.0);
                }
            }
        }
        if sys.is_some() {
            self.last_sys = sys;
        }
        if proc_.is_some() {
            self.last_proc = proc_;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_stat() {
        let s = "cpu  100 0 100 700 100 0 0 0 0 0\ncpu0 1 2 3 4\n";
        let t = parse_proc_stat(s).unwrap();
        assert_eq!(t.total, 1000);
        assert_eq!(t.busy, 200);
    }

    #[test]
    fn parses_self_stat_with_spaces_in_comm() {
        let s = "1234 (weavr (main)) S 1 1234 1234 0 -1 4194560 100 0 0 0 250 50 0 0 20 0 8 0";
        assert_eq!(parse_self_stat(s), Some(300));
    }

    #[test]
    fn sampler_percentages() {
        let mut c = CpuSampler::default();
        c.update(Some(CpuTimes { busy: 100, total: 1000 }), Some(10));
        c.update(Some(CpuTimes { busy: 350, total: 2000 }), Some(60));
        assert!((c.system - 25.0).abs() < 1e-4);
        assert!((c.process - 5.0).abs() < 1e-4);
    }
}
