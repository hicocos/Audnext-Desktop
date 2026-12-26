"""Optional Linux integration matrix. FFmpeg makes test signals, the app does all decoding."""
from pathlib import Path
import subprocess
import sys
import tempfile
import uuid

import media_fixture as media
import site_smoke

CODECS = [
    ("mp3", "libmp3lame", "audio/mpeg"),
    ("m4a", "aac", "audio/mp4"),
    ("flac", "flac", "audio/flac"),
    ("ogg", "libvorbis", "audio/ogg"),
    ("hls", "aac", "application/vnd.apple.mpegurl"),
]


def build(folder, ext, codec, mime):
    args = ["ffmpeg", "-v", "error", "-i", "pipe:0", "-ar", "44100", "-ac", "2", "-c:a", codec]
    if ext == "hls":
        args += ["-f", "hls", "-hls_segment_type", "fmp4", "-hls_time", "2", "-hls_list_size", "0", "stream.m3u8"]
    else:
        args += ["audio." + ext]
    subprocess.run(args, input=media.AUDIO, cwd=folder, check=True)
    if ext != "hls":
        return {"data": (folder / ("audio." + ext)).read_bytes(), "mime": mime}
    manifest = (folder / "stream.m3u8").read_text()
    segments = {}
    for segment in [folder / "init.mp4", *folder.glob("*.m4s")]:
        url = media.MEDIA + "segments/" + str(uuid.uuid4())
        manifest = manifest.replace(segment.name, url)
        segments[url] = segment.read_bytes()
    return {"data": b"", "mime": mime, "manifest": manifest.encode(), "segments": segments}


if __name__ == "__main__":
    library = str(Path(sys.argv[1]).resolve())
    assert library.endswith(".so")
    for args in CODECS:
        print("Testing", args[0], flush=True)
        with tempfile.TemporaryDirectory() as root:
            folder = Path(root)
            sample = build(folder, *args)
            site_smoke.main(folder, library, sample)
        if "manifest" not in sample:
            with tempfile.TemporaryDirectory() as root:
                site_smoke.main(Path(root), library, sample, downloads=True)
