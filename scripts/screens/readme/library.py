"""Puts the README's sample library together in a folder named for display.

Usage: library.py <readme library> <dest>

<readme library> holds the folders the README pictures are taken from (see
README.md here); <dest> is a disposable copy, made fresh, whose last path
component is what rosier shows as the library's name (e.g. /tmp/Pictures).
rosier resolves symbolic links, so the files are copied.

Every file gets a fixed modification time: the FEATURED ones are the newest,
in that order, so the library sorted by Modified opens on a mix of all the
sample library's subjects; the rest follow in path order.
"""
import os, shutil, sys

# (folder in <dest>, folder in <readme library>, files or None for all)
FOLDERS = [
    ("alpha", "alpha", None),
    ("animals", "animals", None),
    ("books", "books", None),
    ("comics", "comics", None),
    ("flowers", "library23k/sources/flowers", None),
    ("landscapes", "landscapes", None),
    ("oneshots-4k", "oneshots-4k", None),
    ("owls", "owls", None),
    ("phone", "phone", None),
    ("portraits", "library23k/sources/portraits", None),
    ("sea", "library23k/sources/sea-sky", [
        "Fishing_2.jpg",
        "Hermione_(ship,_2014),_Sète_2018.jpg",
        "Itsukushima-jinja_torii_at_sunset,_Miyajima,_Japan,_20240816_1812_4144.jpg",
        "Sunset_at_Coal_Oil_Point.jpg",
        "Sunset_on_the_Aresquiers_beach.jpg",
        "Sète's_sunset.jpg",
        "Tavurvur_volcano_edit.jpg",
        "View_of_sunset_over_Eyjafjörður_in_Svalbarðsstrandarhreppur_commune,_Iceland,_20240715_2237_1028.jpg",
    ]),
    ("sea", "library23k/sources/travel", ["West_Bay_Cliffs1.jpg"]),
    ("space", "space", None),
    ("trip", "trip", None),
    ("turtles", "turtles", None),
    ("videos/Big Buck Bunny", "films/Big Buck Bunny", None),
    ("videos/Sintel", "films/Sintel", None),
    ("videos/Tears of Steel", "films/Tears of Steel", None),
    ("videos/Sea & Sky", "pans/Sea & Sky", None),
    ("videos/Travel", "pans/Travel", None),
]

# Parts of the films left out: the end credits, title cards and other parts
# whose thumbnail (the frame 10% in) is mostly text or a wireframe.
LEFT_OUT = {
    "films/Big Buck Bunny/big_buck_bunny_09.mp4",
    "films/Sintel/sintel_00.mp4",
    "films/Sintel/sintel_13.mp4",
    "films/Sintel/sintel_14.mp4",
    "films/Tears of Steel/tears_of_steel_00.mp4",
    "films/Tears of Steel/tears_of_steel_01.mp4",
    "films/Tears of Steel/tears_of_steel_10.mp4",
    "films/Tears of Steel/tears_of_steel_11.mp4",
    "films/Tears of Steel/tears_of_steel_12.mp4",
}

FEATURED = [
    "alpha/Blue_Flower_Transparent_Background.png",
    "portraits/Veil_by_the_sea.jpg",
    "owls/Eurasian_eagle-owl_(44088).jpg",
    "turtles/Tortuga_carey_(Eretmochelys_imbricata),_islas_Ad_Dimaniyat,_Omán,_2024-08-15,_DD_15.jpg",
    "alpha/SunflowerIMG_2257_WP2.png",
    "sea/West_Bay_Cliffs1.jpg",
    "oneshots-4k/taisho_street_4k.png",
    "alpha/Erdbeerkuchen.png",
    "owls/Asian_Barn_Owl_in_Joka_June_2024_by_Tisha_Mukherjee_01.jpg",
    "flowers/Lotus_flower_(978659).jpg",
    "turtles/Yellow_Bellied_Slider_Basking.jpg",
    "portraits/Teal_sky_portrait.jpg",
    "sea/Sète's_sunset.jpg",
    "flowers/Flowers_in_snow_2022_G4.jpg",
    "animals/Portrait_of_a_red_fox_in_Rautas_fjällurskog.jpg",
    "alpha/Bosje_bloemen.png",
    "portraits/Lakeside_portrait.jpg",
    "owls/Short-eared_Owl_5.jpg",
    "turtles/Radiated_tortoise_(Astrochelys_radiata)_Tsimanampetsotsa.jpg",
    "sea/Itsukushima-jinja_torii_at_sunset,_Miyajima,_Japan,_20240816_1812_4144.jpg",
]

NEWEST = 1764460800  # 2025-11-30 00:00 UTC
OLDEST = 1735689600  # 2025-01-01 00:00 UTC


def main():
    src, dest = sys.argv[1], sys.argv[2]
    if os.path.exists(dest):
        shutil.rmtree(dest)
    copied = []
    for to, frm, files in FOLDERS:
        d = os.path.join(dest, to)
        os.makedirs(d, exist_ok=True)
        names = files if files is not None else sorted(os.listdir(os.path.join(src, frm)))
        for name in names:
            path = os.path.join(src, frm, name)
            if os.path.isfile(path) and ".part" not in name and f"{frm}/{name}" not in LEFT_OUT:
                shutil.copyfile(path, os.path.join(d, name))
                copied.append(os.path.join(to, name))
    for rel in FEATURED:
        if rel not in copied:
            sys.exit(f"featured file missing: {rel}")
    rest = sorted(r for r in copied if r not in FEATURED)
    for i, rel in enumerate(FEATURED):
        t = NEWEST - i * 3600
        os.utime(os.path.join(dest, rel), (t, t))
    for i, rel in enumerate(rest):
        t = OLDEST + i * 3600
        os.utime(os.path.join(dest, rel), (t, t))
    print(f"{len(copied)} files in {dest}")


if __name__ == "__main__":
    main()
