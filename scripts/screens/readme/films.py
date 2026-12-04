"""Makes the video clips of the README's sample library.

Usage: films.py <out dir> <sources dir>

  <out dir>/films/src/                   the Blender open movies, downloaded once
                                         from download.blender.org (720p)
  <out dir>/films/<film>/<name>_NN.mp4   each film cut into one-minute parts
  <out dir>/pans/<section>/<name>.mp4    slow pans over photos of <sources dir>
                                         (collect.py's sources folder), listed
                                         under "Video clips" in docs/images/CREDITS.md

Files already there are kept, so a second run only makes what is missing.
Needs curl and ffmpeg.
"""
import os, subprocess, sys, zipfile

FILMS = [
    # (folder, clip name, url, file inside the zip or None)
    ("Big Buck Bunny", "big_buck_bunny",
     "https://download.blender.org/peach/bigbuckbunny_movies/big_buck_bunny_720p_h264.mov.zip",
     "big_buck_bunny_720p_h264.mov"),
    ("Sintel", "sintel", "https://download.blender.org/durian/movies/Sintel.2010.720p.mkv.zip", "Sintel.2010.720p.mkv"),
    ("Tears of Steel", "tears_of_steel", "https://download.blender.org/demo/movies/ToS/tears_of_steel_720p.mov", None),
]

# (section, clip, photo): each pan crosses its photo once in 20 seconds.
PANS = [
    ("Sea & Sky", "Grand_Canyon_sunset_pan", "sea-sky/Grand_Canyon_South_Rim_at_Sunset.jpg"),
    ("Sea & Sky", "Itsukushima_torii_sunset_pan",
     "sea-sky/Itsukushima-jinja_torii_at_sunset,_Miyajima,_Japan,_20240816_1812_4144.jpg"),
    ("Sea & Sky", "Aresquiers_beach_sunset_pan", "sea-sky/Sunset_on_the_Aresquiers_beach.jpg"),
    ("Sea & Sky", "Coal_Oil_Point_sunset_pan", "sea-sky/Sunset_at_Coal_Oil_Point.jpg"),
    ("Sea & Sky", "Sete_sunset_pan", "sea-sky/Sète's_sunset.jpg"),
    ("Sea & Sky", "Paijanne_sunset_pan", "sea-sky/Päijänne_and_päijätsalo.jpg"),
    ("Travel", "Annapurna_panorama_pan", "travel/Snowy_Annapurna_Range_-_panorama.jpg"),
    ("Travel", "Himalayas_Nepal_pan", "travel/Himalayas,_Nepal.jpg"),
    ("Travel", "Kirkjufell_pan", "travel/Kirkjufell,_Iceland,_20240714_1631_0713.jpg"),
    ("Travel", "West_Bay_Cliffs_pan", "travel/West_Bay_Cliffs1.jpg"),
]
PAN_SECONDS = 20


def run(*cmd):
    subprocess.run(cmd, check=True)


def duration(path):
    out = subprocess.run(["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", path],
                         capture_output=True, text=True, check=True).stdout
    return float(out)


def film(out, folder, name, url, inner):
    src = os.path.join(out, "films", "src")
    os.makedirs(src, exist_ok=True)
    movie = os.path.join(src, inner or os.path.basename(url))
    if not os.path.exists(movie):
        download = os.path.join(src, os.path.basename(url))
        if not os.path.exists(download):
            run("curl", "-fsSL", "--retry", "5", "-o", download + ".part", url)
            os.replace(download + ".part", download)
        if inner:
            with zipfile.ZipFile(download) as z:
                member = next(m for m in z.namelist() if m.endswith(inner))
                with z.open(member) as r, open(movie + ".part", "wb") as w:
                    while chunk := r.read(1 << 20):
                        w.write(chunk)
            os.replace(movie + ".part", movie)
            os.remove(download)
    dest = os.path.join(out, "films", folder)
    os.makedirs(dest, exist_ok=True)
    parts = int(duration(movie) // 60) + 1
    for i in range(parts):
        clip = os.path.join(dest, f"{name}_{i:02d}.mp4")
        if os.path.exists(clip):
            continue
        run("ffmpeg", "-v", "error", "-y", "-ss", str(i * 60), "-i", movie, "-t", "60", "-map", "0:v:0", "-map", "0:a:0?",
            "-c:v", "libx264", "-preset", "veryfast", "-crf", "22", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "128k",
            "-movflags", "+faststart", clip + ".part.mp4")
        os.replace(clip + ".part.mp4", clip)
        print(f"made {folder}/{os.path.basename(clip)}", flush=True)


def pan(out, sources, section, name, photo):
    dest = os.path.join(out, "pans", section)
    os.makedirs(dest, exist_ok=True)
    clip = os.path.join(dest, f"{name}.mp4")
    if os.path.exists(clip):
        return
    # 1080p: the photo scaled to at least 2400 x 1350, a 1920 x 1080 window
    # moving from its left edge to its right.
    vf = (f"scale=w='trunc(max(2400,iw*1350/ih)/2)*2':h=-2,crop=1920:1080:x='(iw-ow)*t/{PAN_SECONDS}':y='(ih-oh)/2',"
          "format=yuv420p")
    run("ffmpeg", "-v", "error", "-y", "-loop", "1", "-framerate", "30", "-i", os.path.join(sources, photo),
        "-t", str(PAN_SECONDS), "-vf", vf, "-c:v", "libx264", "-preset", "veryfast", "-crf", "20",
        "-movflags", "+faststart", clip + ".part.mp4")
    os.replace(clip + ".part.mp4", clip)
    print(f"made {section}/{name}.mp4", flush=True)


def main():
    out, sources = sys.argv[1], sys.argv[2]
    for section, name, photo in PANS:
        pan(out, sources, section, name, photo)
    for f in FILMS:
        film(out, *f)


if __name__ == "__main__":
    main()
