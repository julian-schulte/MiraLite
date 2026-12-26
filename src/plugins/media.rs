use crate::i18n::{self, Language};
use std::process::Command;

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

/// Poll the currently playing track from Windows SMTC or macOS Music/Spotify.
/// Never panics or errors loudly if no media player is active.
pub fn poll_media() -> MediaState {
    #[cfg(target_os = "windows")]
    {
        poll_windows_smtc()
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
fn poll_windows_smtc() -> MediaState {
    use std::os::windows::process::CommandExt;

    let script = r#"
try {
  Add-Type -AssemblyName System.Runtime.WindowsRuntime
  $mgrType = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionManager,Windows.Media.Control,ContentType=WindowsRuntime]
  $asTask = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object { $_.Name -eq 'AsTask' -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1' })[0]
  $op = $mgrType::RequestAsync()
  $task = $asTask.MakeGenericMethod($mgrType).Invoke($null, @($op))
  $mgr = $task.GetAwaiter().GetResult()
  $session = $mgr.GetCurrentSession()
  if ($null -eq $session) { return }
  $info = $session.GetPlaybackInfo()
  $propsOp = $session.TryGetMediaPropertiesAsync()
  $propsType = [Windows.Media.Control.GlobalSystemMediaTransportControlsSessionMediaProperties,Windows.Media.Control,ContentType=WindowsRuntime]
  $props = $asTask.MakeGenericMethod($propsType).Invoke($null, @($propsOp)).GetAwaiter().GetResult()
  $status = if ($info.PlaybackStatus -eq 'Playing') { '1' } else { '0' }
  Write-Output "$status|$($props.Title)|$($props.Artist)"
} catch {}
"#;

    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]);
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

    let Ok(output) = cmd.output() else {
        return MediaState::default();
    };
    if !output.status.success() {
        return MediaState::default();
    }
    let line = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let mut parts = line.splitn(3, '|');
    let playing = parts.next() == Some("1");
    let title = parts.next().unwrap_or("").trim().to_string();
    let artist = parts.next().unwrap_or("").trim().to_string();
    MediaState {
        title,
        artist,
        is_playing: playing,
    }
}

#[cfg(target_os = "macos")]
fn poll_macos_media() -> MediaState {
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
