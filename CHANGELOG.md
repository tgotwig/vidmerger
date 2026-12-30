# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed

- FLAC files can be merged (#188). Before, they were converted to AAC, which a `.flac` file cannot hold, and the merge failed. The output is lossless if all files have the same sample rate, number of channels and bit depth. Otherwise they are converted to match the first file.
- Other audio files keep their codec too: AC-3, AU, DTS, MP2, Ogg, Opus and WAV, and the audio of MPEG and WebM videos. Before, these merges failed, or wrote AAC into a `.wav` file. Here too, a file with another sample rate or number of channels is converted to match the first file. This also works for MP3 now.
- Music files with cover images can be merged. The output gets the cover of the first file if every file has a cover of the same image type and the format can hold it (e.g. FLAC, MP3 and M4A). Before, most of these merges failed.
- The order of merging shows file names with a `'` in full. Before, `15-the-cs'-world.mp4` was shown as `-world.mp4`. Only the list was wrong, the merge used the right files.

## 🎉 [0.4.5] - 2026-12-15

### Added

- `--clean` deletes the temporary folders that `--scan` lists and shows the space it freed. It asks first (skip with `-y`) and needs neither FFmpeg nor a target folder.
- `--scan` lists the temporary folders of Vidmerger with the disk space each one uses, and the total at the end (#170). It needs neither FFmpeg nor a target folder. Useful after `--skip-cleanup` or a failed run. In a terminal it then offers to delete them: ENTER deletes, ESC keeps them. With `-y` it deletes them without asking.

### Changed

- Temporary folders are now named `vidmerger-run-<id>`, so `--scan` can tell them apart from folders of other programs. Older folders are still found by the files Vidmerger writes into them.

### Fixed

- Chapters of the inputs are no longer lost (#109). Each input still becomes one chapter named after its file, and its own chapters are added as they are, moved to where that input starts. MP4 and MOV store only start times, so there a chapter ends where the next one starts.
- On Windows, chapters of cropped inputs get the title from the file name again. Before, the title held part of the temporary folder path, e.g. `run-ab12cd34\cropper\1 - Clip A`.
- Chapter titles with `=`, `;`, `#` or `\` are written correctly. Before, these characters broke or cut the title.
- Black bars are cropped even when `cropdetect` reads them a few pixels apart from scene to scene. Readings within 1% of the frame size now count as the same bars, so 4K films with dark scenes are cropped too.
- MP4 files with chapters are copied again instead of re-encoded (#178). FFmpeg stores chapters as a data track, which forced a conversion before. Data tracks (chapters or timecode) at the end of a file no longer force a conversion, even when only some inputs have them. The merge drops them: the output gets its chapters from Vidmerger and no timecode track.

## 🎉 [0.4.4] - 2026-12-04

### Changed

- Removed the dependencies `term-painter`, `system_shutdown` and `stdext`, because Debian does not package them (#43). Every remaining dependency is in Debian unstable.
- Paths are colored only when the output goes to a terminal, so piped or logged output has no color codes. `NO_COLOR` turns the colors off.
- On Linux, `--shutdown` runs `systemctl poweroff`, then `loginctl poweroff`, then `shutdown -h now`, until one works. macOS still asks System Events to shut down, and Windows runs `shutdown /s /t 0`.

## 🎉 [0.4.3] - 2026-11-20

### Added

- The temporary files are removed after the output file is created. Use `--skip-cleanup` to keep them.
- The run prints where temporary files go before they are created.
- The "Removing black bars" step shows the same 0–100% progress bar as the merge.

### Changed

- The cropper crops when 50% of sampled frames agree, instead of all of them, so long films with bars are cropped too (#119, #126).
- The cropper skips files whose quick check finds no bars, so clean files no longer wait for the full check (#120).

### Fixed

- The cropper keeps the source bitrate on inputs of 60 seconds or longer that report one, and HEVC stays HEVC on every OS (#119).
- Extra video tracks and cover images are kept when inputs are re-encoded, if every input has the same ordered video layout and MP4 can hold each stream. Ordinary BMP video is not kept. Covers stay marked as cover images (#125).
- Ctrl+C now exits the merge confirmation prompt.
- A cropped input is copied into the merge without a second re-encode, when its audio, layout, and size match the other inputs. Inputs that fail those checks are still re-encoded.
- A cover image (e.g. PNG) is kept in the merged file when every input has one with the same codec. Otherwise covers are dropped, so the merge does not fail.
- The black bar crop progress bar counts video frames, so it no longer jumps to 100% at the start when a file has subtitles.
- Inputs with fewer audio tracks get silent tracks before the merge, so the merged file keeps every track.
- Subtitles no longer force every input to be re-encoded. Inputs with matching subtitles are copied.
- On macOS, the black bar crop decodes with VideoToolbox, which cuts CPU load and heat. On a 4K film test, CPU time fell from about 349 s to 52 s.
- Inputs whose video size differs from the most common size are scaled and padded to it before the merge, so cropped and uncropped files can be merged together.
- Cropping no longer re-encodes the other inputs before the merge. Inputs are assumed to share one video codec (all H.264 or all HEVC).

## 🎉 [0.4.2] - 2026-10-18

### Added

- **Cropper** which removes black bars from the videos before the merge (#50). It runs after the FPS changer and only when at least one video has bars. It samples about 66 frames spread over each video, so a black opening does not hide the bars, and it crops only where the bars are found. Videos without bars are copied unchanged, and when any video is cropped, all videos are converted so they can be merged. Rotated videos are compared in their displayed orientation. Can be skipped by `--skip-cropper`.
- GPU video encoding for merging (#46). macOS uses VideoToolbox. On Linux and Windows, the first working GPU encoder (NVIDIA NVENC, Intel QSV, or AMD AMF) is used. If none works, the CPU encoder `libx264` is used.

### Fixed

- Each input is now checked before the merge starts. If every input fits the output, they are copied as they are. If any input does not fit, all inputs are converted so their codecs match. MP3 output keeps MP3 audio (#102).
- Chapter start times no longer drift earlier with each episode (#48). Chapter times are now stored in milliseconds, and each boundary is calculated from the running total of clip durations instead of whole seconds per clip.
- Merging `.mov` inputs with a `tmcd` timecode stream no longer fails (#53). The timecode track is dropped with `-write_tmcd 0`, and if the merge still fails, each input is converted to MP4 and the merge is retried (#100).
- Merging into MP4-family outputs no longer fails when an input has `pcm_alaw` audio (#17). The audio is re-encoded to AAC (`-c:a aac`) during the merge, because MP4 containers cannot store `pcm_alaw`.

## 🎉 [0.4.1] - 2026-10-15

### Added

- A progress bar from 0% to 100% is shown during the merge and FPS adjustment steps (#1). It uses FFmpeg's progress output and is hidden in verbose mode.

### Changed

- `--help` prints a diagram.

### Fixed

- Preserve filename order when merging videos after FPS conversion (#91).
- Files with a single quote (`'`) in their name no longer cause an error (#69). FFmpeg and ffprobe are now started with direct argument passing instead of through a shell.
- Files are sorted naturally, so `2` comes before `10` when numbers are not zero-padded (#41).

## 🎉 [0.4.0] - 2024-04-20

### Added

- `--verbose` which prints detailed logs.

### Changed

- Chapters will now be included during the merge phase, seperate chapterer phase gets removed.
- It will not wait anymore for a few seconds at the beginning, instead it will print the merge order and wait for you to press ENTER or ESC to continue or not.
- Videos with changed fps from fps_changer will be stored in <TMP_DIR>/fps_changer.
- Selector now case-insensitive, so it selects mp4 and MP4 etc.

### Removed

- Remove `--skip-wait`

### Fixed

- Fix wrong success message after merge failed.

## 🎉 [0.3.2] - 2024-01-14

### Added

- **Chapterer** which creates `output.*` with chapters in it, everything in between the first `-` till the fill extension of the input files will be used as chapter titles 📖. Can be skipped by `--skip-chapterer`.

### Fixed

- Keep subtitles with merger
- Fix --help and others cmds if ffmpeg is not available
- Fix filter function which filtered out files with multiple dots in the filename

## 🎉 [0.3.1] - 2023-01-26

### Fixed

- Print files from FPS Changer in correct order
- Merge files in correct order
- Fix wrong fps detection for floating point numbers

## 🎉 [0.3.0] - 2023-01-25

### Added

- `--skip-wait` which skips the wait time for reading
- **FPS Changer** which detects different fps values and scales down to the lowest number, or an fps value specified via `--fps`, this feature can also be skipped via `--skip-fps-changer`. None of the original videos will be deleted, instead it generates new ones from the originals in an temporary folder and merges with those

### Changed

- Set all `ffmpeg` supported video and audio formats as default
- Make binaries tiny: [johnthagen/min-sized-rust](https://github.com/johnthagen/min-sized-rust)
- Make logs short and consistent
- Panic with error message from ffmpeg if something goes wrong

### Removed

- Remove `--preview`
- Remove `--scale`

### Fixed

- Wraps ffmpeg arguments in quotes to avoid spacing issues
- Works now with folder names which starts with a dot

## 🎉 [0.2.0] - 2022-05-09

### Changed

- Files like `list.txt` and scaled videos will be created inside a temporary folder where the endpoint looks like `8EbQrP3j`:
  - MacOS: `/var/folders/q9/lgznjs3170b27wn5k9jd54g80000gn/T/<8-RAND-CHARS>`
  - Linux: `/tmp/<8-RAND-CHARS>`
  - Windows: `~/AppData/Local/Temp/<8-RAND-CHARS>`
- Video files starting with a `.` will be ignored (can be the case when dealing with network volumes)
- Append the following message to the success message: `(it can still be broken 🙈)`

### Fixed

- Set `-safe 0` to get rid of `[concat @ 0x55c6fb1e7600] Unsafe file name`

## 🎉 [0.2.0] - 2021-09-05

### Added

- Added `--shutdown` flag for doing a system shutdown after script execution

### Changed

- Improved `--preview`

## 🎉 [0.1.5] - 2021-07-04

### Added

- Scaling videos with the `--scale` / `-s` flag and a value like `320:240` before merging

### Changed

- Wait for `3 seconds` before merging after showing the merge order for having time to read
- Improved logging

### Fixed

- Small fix for the printed ffmpeg command

## 🎉 [0.1.4] - 2020-10-02

### Added

- The `--preview` flag was added

### Changed

- Vidmerger can now run without the `--format` flag

## 🎉 [0.1.2] - 2020-07-29

### Fixed

- Fix issues with backslash-paths on Windows

## 🎉 [0.1.1] - 2020-06-27

### Added

- Show merge-order before merging
