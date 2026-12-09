
<div align="right">
  <details>
    <summary >🌐 Language</summary>
    <div>
      <div align="center">
        <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=en">English</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=zh-CN">简体中文</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=zh-TW">繁體中文</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=ja">日本語</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=ko">한국어</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=hi">हिन्दी</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=th">ไทย</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=fr">Français</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=de">Deutsch</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=es">Español</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=it">Italiano</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=ru">Русский</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=pt">Português</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=nl">Nederlands</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=pl">Polski</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=ar">العربية</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=fa">فارسی</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=tr">Türkçe</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=vi">Tiếng Việt</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=id">Bahasa Indonesia</a>
        | <a href="https://openaitx.github.io/view.html?user=tgotwig&project=vidmerger&lang=as">অসমীয়া</
      </div>
    </div>
  </details>
</div>

<!-- https://github.com/elsewhencode/project-guidelines/blob/master/README.sample.md -->

<p align="center"><a><img src="img/merge.gif" alt="img/merge.gif"/></a></p>

<h1 align="center">Vidmerger</h1>
<p align="center">A wrapper around FFmpeg which simplifies merging of multiple videos.</p>

![demo.png](img/demo.png)

## 🙉 What is this exactly?

Vidmerger is a command-line-tool which uses **ffmpeg** to merge multiple video-files with the same file-extension into one file, for example running `vidmerger .` on mp4 files would create a merged video called `output.mp4` 🐣

Here is the usage help of vidmerger 🤗

```shell
A wrapper around ffmpeg which simplifies merging multiple videos 🎞  Everything in between the first `-` till the fill extension of the input files will be used as chapter titles 📖.

Usage: vidmerger [OPTIONS] <TARGET_DIR>

Arguments:
  <TARGET_DIR>  Sets the input file to use

Options:
  -f, --format <format>   Specifies which formats should be merged individually, the default is 👉 3g2,3gp,aac,ac3,alac,amr,ape,au,avi,awb,dts,f4a,f4b,f4p,f4v,flac,flv,m4a,m4b,m4p,m4r,m4v,mkv,mov,mp2,mp3,mp4,mpeg,mpg,oga,ogg,ogm,ogv,ogx,opus,pcm,spx,wav,webm,wma,wmv
      --fps <fps>         Generates videos inside a temporary folder with this fps value and merges them
      --shutdown          For doing a shutdown at the end (needs sudo)
      --skip-fps-changer  Skips the fps changer
      --skip-cropper      Skips the cropper that removes black bars
      --skip-cleanup      Keeps the temporary files after the merge
  -y, --yes               Skips confirmation of merge order
      --verbose           Prints detailed logs
  -h, --help              Print help
  -V, --version           Print version

<DIAGRAM_FROM_BELOW>
```

```mermaid
%%{init: {'themeVariables': { 'mainBkg': 'white', 'nodeBorder': 'black' }}}%%
graph LR;
VideoA((Video_A))-->Vidmerger;
VideoB((Video_B))-->Vidmerger;
Vidmerger-->|no fps mismatch detected| A_B_SAME_FPS((("A+B_SAME_FPS")));
Vidmerger-->FPS_Changer-->A_B_SAME_FPS;
A_B_SAME_FPS-->|black bars detected| Cropper;
A_B_SAME_FPS-->|no black bars detected| Merger;
Cropper-->Merger;
Merger-->Output((A+B+Chapters));
```

| Feature     | Description                                                                                                                                                                                                                                     |
| :---------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Selector    | Iterates through [this list of file endings](src/main.rs#L34), selects all files which matches with the current file ending except ones which start with a dot. The list can be overwritten by `--format` or `-f`, example: `--format mp4,mkv`. |
| FPS_Changer | After detecting not matching fps values, it scales all the higher fps videos down to the lowest detecting fps value. Can be skipped by `--skip-fps-changer`. The desired fps value can be set by `--fps`, example: `--fps 23.976`.              |
| Cropper     | Detects black bars on each video and crops them away before the merge. Videos without bars are not cropped, but if at least one video is cropped, all inputs are converted so the merge uses one codec. Can be skipped by `--skip-cropper`. |
| Merger      | Finally, it merges the videos and adds chapters. Chapter titles are automatically extracted from the input file names — specifically, the text between the first dash and the file extension. Example: `Video_A - Chapter 1.mp4`. |

## ✨ Installing / Getting started

You can install it on all the three major operating systems 🤗

### ARM

| Platform | Packager                                                                             | Command                                                                                                                                                                                                                                                                                                                                |
| :------- | :----------------------------------------------------------------------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 🍎 MacOS  | 🍺 [Homwbrew](https://github.com/TGotwig/homebrew-vidmerger/blob/master/vidmerger.rb) | brew tap tgotwig/vidmerger<br>brew install vidmerger                                                                                                                                                                                                                                                                                   |
| 🐧 Linux  | 📦 [APT](https://tgotwig.github.io/vidmerger)                                         | sudo curl -fsSLo /etc/apt/sources.list.d/vidmerger.sources https://tgotwig.github.io/vidmerger/vidmerger.sources<br>sudo apt update && sudo apt install vidmerger |
| 🐧 Linux  | 🎩 [DNF](https://tgotwig.github.io/vidmerger)                                         | # AlmaLinux or Rocky Linux 10 (also with yum): first `sudo dnf install epel-release` for FFmpeg, RHEL 10: first [enable EPEL](https://docs.fedoraproject.org/en-US/epel/getting-started/)<br>sudo curl -fsSLo /etc/yum.repos.d/vidmerger.repo https://tgotwig.github.io/vidmerger/vidmerger.repo<br>sudo dnf install vidmerger<br># Without an NVIDIA or AMD GPU, re-encoding (e.g. for cropping) needs FFmpeg with libx264 (H.264) or libx265 (HEVC), like `ffmpeg` from RPM Fusion |
| 🐧 Linux  | 🍺 CURL                                                                               | sudo curl -L https://github.com/tgotwig/vidmerger/releases/download/0.4.4/vidmerger-linux-arm64.tar.gz -o /tmp/vidmerger-linux-arm64.tar.gz && sudo tar -xzvf /tmp/vidmerger-linux-arm64.tar.gz -C /usr/local/bin                                                                                                                      |

### X64

| Platform | Packager                                                                                   | Command                                                                                                                                                                                                                                                                                                                                |
| :------- | :----------------------------------------------------------------------------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 🍎 MacOS  | 🍺 [Homwbrew](https://github.com/TGotwig/homebrew-vidmerger/blob/master/vidmerger.rb)       | brew tap tgotwig/vidmerger<br>brew install vidmerger                                                                                                                                                                                                                                                                                   |
| 🐧 Linux  | 📦 [APT](https://tgotwig.github.io/vidmerger)                                               | sudo curl -fsSLo /etc/apt/sources.list.d/vidmerger.sources https://tgotwig.github.io/vidmerger/vidmerger.sources<br>sudo apt update && sudo apt install vidmerger |
| 🐧 Linux  | 🎩 [DNF](https://tgotwig.github.io/vidmerger)                                               | # AlmaLinux or Rocky Linux 10 (also with yum): first `sudo dnf install epel-release` for FFmpeg, RHEL 10: first [enable EPEL](https://docs.fedoraproject.org/en-US/epel/getting-started/)<br>sudo curl -fsSLo /etc/yum.repos.d/vidmerger.repo https://tgotwig.github.io/vidmerger/vidmerger.repo<br>sudo dnf install vidmerger<br># Without an NVIDIA or AMD GPU, re-encoding (e.g. for cropping) needs FFmpeg with libx264 (H.264) or libx265 (HEVC), like `ffmpeg` from RPM Fusion |
| 🐧 Linux  | 🏹 [Pacman](https://tgotwig.github.io/vidmerger)                                            | curl -fsSL https://tgotwig.github.io/vidmerger/vidmerger.asc \| sudo pacman-key --add -<br>sudo pacman-key --lsign-key EC2814A6503E4D65625A64BB6674CB75B136775E<br>printf '\n[vidmerger]\nServer = https://tgotwig.github.io/vidmerger/arch/$arch\n' \| sudo tee -a /etc/pacman.conf<br>sudo pacman -Syu vidmerger |
| 🐧 Linux  | 🍺 [Homwbrew](https://github.com/TGotwig/homebrew-linux-vidmerger/blob/master/vidmerger.rb) | brew tap tgotwig/linux-vidmerger<br>brew install vidmerger                                                                                                                                                                                                                                                                             |
| 🐧 Linux  | 🍺 CURL                                                                                     | sudo curl -L https://github.com/TGotwig/vidmerger/releases/latest/download/vidmerger-linux.tar.gz -o /tmp/vidmerger-linux.tar.gz && sudo tar -xzvf /tmp/vidmerger-linux.tar.gz -C /usr/local/bin                                                                                                                                       |
| 🏳️‍🌈 Windows | 🍫 [Chocolatey](https://community.chocolatey.org/packages/vidmerger)                        | choco install ffmpeg # prerequisite<br>choco install vidmerger                                                                                                                                                                                                                                                                         |

### Cargo (all platforms)

If you have [Rust](https://rustup.rs) installed, you can build and install it from [crates.io](https://crates.io/crates/vidmerger) 🦀 FFmpeg must be installed as well.

```bash
cargo install vidmerger --locked
```

### Docker (ARM & X64)

You can also use Docker to run vidmerger without installing anything except Docker, hosted on [Dockerhub](https://hub.docker.com/r/tgotwig/vidmerger) 🐳

```bash
docker container run -it -v <PATH-TO-YOUR-VIDEOS>:/data tgotwig/vidmerger
```

Examples with Bash:

```bash
docker container run tgotwig/vidmerger --help
docker container run tgotwig/vidmerger --version
docker container run -it -v ./data/call_merger:/data tgotwig/vidmerger
```

## ⚙️ Developing

The primary requirements are rust, ffmpeg, and go-task 🔧

If you see anything to improve, just create an [issue](https://github.com/tgotwig/vidmerger/issues) or directly open a [pull request](https://github.com/tgotwig/vidmerger/pulls) 🤗✨

## 🧪 Tests

For major and linting tests, as well as counting: `task test`

## 🌟 Style guide

- [rust-clippy](rust-clippy)
- [rls-vscode](https://github.com/rust-lang/rls-vscode)
