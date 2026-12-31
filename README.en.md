**English** · [简体中文](README.md)

# VRCue

VRCue is a video caching tool for VRChat. It downloads queued videos in advance so playback can start from the local cache. When you replay a video, VRCue reuses any cached data to reduce repeat downloads.

![Overview with cache hit rate, storage, download and local playback speeds, and active tasks](docs/screenshots/en/overview.png)

| Cache files | Sources |
| :---: | :---: |
| ![Cached videos and thumbnails](docs/screenshots/en/cache.png) | ![Source groups and retention rules](docs/screenshots/en/sources.png) |
| **Connection diagnostics** | **Settings** |
| ![VRChat connection and decoder checks](docs/screenshots/en/diagnostics.png) | ![Appearance, storage and download settings](docs/screenshots/en/settings.png) |

The screenshots use simulated videos, statistics and diagnostic results.

## Main features

- **Video resolution and downloads.** VRCue automatically handles supported videos passed through VRChat’s resolver. You can also add direct media URLs or YouTube links. Supported formats include common HTTP(S) media files, unencrypted HLS, and static DASH video on demand.
- **Public queue preloading.** VRCue detects queued videos, removes duplicates, and starts downloading ahead of playback. If a world provides no queue data, caching starts with the first playback request.
- **Group download limits.** PyPyDance defaults to its own limit of three simultaneous videos with four threads each. Other groups follow the global settings by default. Choose Sources → Edit limits to change or reset a group. All groups share the global download slots.
- **Local HTTP streaming.** Start watching while the download is still in progress. In-game playback, seeking, and desktop previews share the same cache. Replays read from disk whenever possible.
- **Automatic archiving by source.** VRCue files completed downloads by source. By default, new PyPyDance, WannaDance, and DuDuFit videos use persistent storage, while YouTube videos are kept for seven days.
- **Video source management.** VRCue discovers new domains automatically. Create groups, move domains in bulk, and set individual rules to keep videos persistently, expire them after a set time, or log the source without caching.
- **Automatic codec installation.** At startup, VRCue checks Windows for missing codecs and by default installs VP9, AV1, MPEG-2, and Web Media Extensions (Ogg Vorbis) from Microsoft Store as needed. It also requests H.265/HEVC and Dolby AC-3 extensions, subject to device and account eligibility.
- **YouTube sign-in.** Sync your session through the Chrome or Edge extension, sign in within VRCue, or import cookies manually so the downloader can resolve videos that require sign-in.
- **Cache browsing and cleanup.** Browse thumbnails, preview videos, or copy a temporary URL for a local player. Adjust retention per video, delete files in bulk, or automatically clear expired entries.

## How it works

VRCue separates URL resolution from media delivery. A bridge on the VRChat side returns playback URLs, while a background service, `VRCueHost.exe`, downloads, caches, and serves the media locally.

1. **Queue monitoring and deduplication.** The service reads new VRChat log entries and identifies distinct videos in public queues. Preloading, in-game playback, and desktop previews share one download task per video.
2. **URL resolution and cache lookup.** The bridge requests a playback URL from the service over a Windows named pipe. The service checks domain restrictions, source rules, and the cache index before returning a local HTTP URL for eligible requests. VRChat's original resolver handles requests when the service is offline or domain restrictions apply.
3. **On-demand reads and downloads.** The player requests byte ranges over HTTP. The service reads cached bytes directly from disk. If the source supports range requests and supplies a strong ETag to verify the file version, the service downloads 1 MiB blocks, prioritizing those needed for playback or seeking. Otherwise, it downloads sequentially and serves data as soon as it reaches disk.
4. **Segment caching.** For supported unencrypted HLS and static DASH video on demand, the service parses the manifest, deduplicates segments by URL and byte range, and stores them in a single indexed `.vrcpack` file for reuse.

Players that fetch media directly may bypass VRChat's resolver and miss the local cache.

## Quick start

You'll need Windows 10 or 11 (x64) and the WebView2 Runtime.

1. Extract the entire portable package to a writable folder. Keep the `Tools` folder next to `VRCue.exe`.
2. Run `VRCue.exe`. If VRChat or an older cache tool is running, leave VRCue in the tray. Once both close, VRCue verifies and backs up the original `yt-dlp.exe` and installs the bridge.
3. Choose **Set up automatically**. This adds a local hosts entry and a Windows proxy exception and may require administrator approval. You can skip this step and configure it later in Diagnostics.
4. Open **Connection diagnostics** and check that all six connection checks and eight decoders pass. If a connection check, H.264 or AAC fails, follow the repair steps in the warning. Missing other decoders limits support for those formats. Warnings never block playback, downloads or caching.
5. Once connected, requests that allow local playback start the cache service and show the VRCue icon in the Windows notification area. Click the icon to open the main window.

**Before first launch**, create an empty `Data/CodecAutoInstall.disabled` file in the application folder if you want to prevent VRCue from automatically installing missing free decoders and accepting the associated Store agreements.

**Updating VRCue.** By default VRCue checks [GitHub Releases](https://github.com/PorkBellyVillage/VRCue/releases/latest) at startup. When prompted, close VRChat, stop playback and choose **Update and restart**. Your settings and cache are preserved. Go to **Settings → App updates** to check manually or turn off startup checks.

**Before moving or uninstalling VRCue**, close VRChat and restore the original resolver in Settings under VRChat integration. Only cache content you have permission to access and save.

[User guide](docs/portable.en.txt) · [Setup and recovery (Chinese)](docs/vrchat-routing.md) · [YouTube sign-in (Chinese)](docs/youtube-sign-in.md)

[Building from source (Chinese)](docs/development.md) · [Architecture (Chinese)](docs/architecture.md) · [Commits and releases (Chinese)](CONTRIBUTING.md)
