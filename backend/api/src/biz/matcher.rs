use regex::Regex;
use std::sync::LazyLock;

pub const DEFAULT_TEMPLATE: &str = "{TASKNAME}.{SXX}E{E}.{EXT}";

static SEASON: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)s([0-9]+)(?:[ ._-]*e([0-9]+)|$|[^a-z0-9])|第\s*([0-9]+)\s*季").unwrap()
});
static EPISODE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:^|[^a-z0-9])e([0-9]+)(?:$|[^a-z0-9])|第\s*([0-9]+)\s*集|^([0-9]+)(?:$|\s*-)",
    )
    .unwrap()
});

pub struct Rules {
    season: u16,
    filter: Regex,
    template: String,
    saved_name: Regex,
}

impl Rules {
    pub fn new(title: &str, season: u16, filter: &str, template: &str) -> Result<Self, String> {
        let filter = Regex::new(filter).map_err(|e| format!("文件过滤正则无效：{e}"))?;
        if !template.ends_with(".{EXT}") || template.matches("{E}").count() != 1 {
            return Err("命名模板需要一个 {E}，并以 .{EXT} 结尾".into());
        }
        let fixed = template
            .replace("{SXX}", &format!("S{season:02}"))
            .replace("{SS}", &format!("{season:02}"))
            .replace("{S}", &season.to_string());
        let stem = fixed.strip_suffix(".{EXT}").unwrap();
        let literal = stem.replace("{TASKNAME}", "").replace("{E}", "");
        if literal.contains(['{', '}', '/', '\\']) {
            return Err("命名模板含未知变量或路径分隔符".into());
        }
        let title = title.replace(['/', '\\'], "_");
        let (before, after) = stem.split_once("{E}").unwrap();
        let before = before.replace("{TASKNAME}", &title);
        let after = after.replace("{TASKNAME}", &title);
        // Custom names must be recognizable on the next directory scan, even without SxxExx.
        let saved_name = Regex::new(&format!(
            "^{}([0-9]+){}$",
            regex::escape(&before),
            regex::escape(&after)
        ))
        .map_err(|e| e.to_string())?;
        Ok(Self {
            season,
            filter,
            template: format!("{before}{{E}}{after}"),
            saved_name,
        })
    }

    pub fn identify(&self, name: &str, saved: bool) -> Option<u32> {
        let (stem, ext) = name.rsplit_once('.')?;
        if !matches!(
            ext.to_ascii_lowercase().as_str(),
            "mp4" | "mkv" | "avi" | "mov" | "m4v" | "ts" | "webm" | "flv" | "wmv"
        ) {
            return None;
        }
        if saved {
            if let Some(captures) = self.saved_name.captures(stem) {
                return captures[1].parse().ok();
            }
        } else if !self.filter.is_match(name) {
            return None;
        }
        if let Some(captures) = SEASON.captures(stem) {
            let season = captures.get(1).or_else(|| captures.get(3))?;
            if season.as_str().parse::<u16>().ok()? != self.season {
                return None;
            }
            if let Some(episode) = captures.get(2) {
                return episode.as_str().parse().ok();
            }
        }
        EPISODE
            .captures(stem)?
            .iter()
            .skip(1)
            .flatten()
            .next()?
            .as_str()
            .parse()
            .ok()
    }

    pub fn rename(&self, number: u32, name: &str) -> String {
        let ext = name.rsplit('.').next().unwrap();
        format!(
            "{}.{ext}",
            self.template.replace("{E}", &format!("{number:02}"))
        )
    }
}
