use crate::i18n::{self, Language};

#[derive(Debug, Clone, Default)]
pub struct MediaState {
    pub title: String,
    pub artist: String,
    pub is_playing: bool,
}

impl MediaState {
    pub fn display_line(&self, lang: Language) -> String {
        if self.title.is_empty() {
            i18n::t(lang, "canvas.media_idle")
        } else if self.artist.is_empty() {
            self.title.clone()
        } else {
            format!("{} — {}", self.artist, self.title)
        }
    }
}

/// Poll the currently playing track via native Windows WinRT SMTC (zero subprocesses)
/// or macOS AppleScript (`Spotify` / `Music`).
pub fn poll_media() -> MediaState {
    #[cfg(target_os = "windows")]
    {
        poll_windows_smtc_native().unwrap_or_default()
    }
    #[cfg(target_os = "macos")]
    {
        poll_macos_media()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        MediaState::default()
    }
}

#[cfg(target_os = "windows")]
fn poll_windows_smtc_native() -> windows::core::Result<MediaState> {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };

    let mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.get()?;
    let session = mgr.GetCurrentSession()?;
    let playback = session.GetPlaybackInfo()?;
    let is_playing =
        playback.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
    let props = session.TryGetMediaPropertiesAsync()?.get()?;
    let title = props.Title()?.to_string_lossy().trim().to_string();
    let artist = props.Artist()?.to_string_lossy().trim().to_string();

    Ok(MediaState {
        title,
        artist,
        is_playing,
    })
}

#[cfg(target_os = "macos")]
fn poll_macos_media() -> MediaState {
    use std::process::Command;

    for app in ["Spotify", "Music"] {
        let script = format!(
            r#"if application "{app}" is running then
  tell application "{app}"
    if player state is playing then
      return "1|" & (name of current track) & "|" & (artist of current track)
    end if
  end tell
end if
return ""#
        );
        if let Ok(out) = Command::new("osascript").args(["-e", &script]).output() {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if let Some(rest) = s.strip_prefix("1|") {
                    let mut parts = rest.splitn(2, '|');
                    return MediaState {
                        is_playing: true,
                        title: parts.next().unwrap_or("").to_string(),
                        artist: parts.next().unwrap_or("").to_string(),
                    };
                }
            }
        }
    }
    MediaState::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poll_media_runs_natively_without_panicking() {
        let st = poll_media();
        let line = st.display_line(Language::En);
        assert!(!line.is_empty());
    }
}
