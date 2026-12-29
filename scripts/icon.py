import os

from PIL import Image

ORANGE = (255, 122, 0, 255)
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
GRIDS = {
    16: """
....#####.......
..#########.....
.###.....###....
.##.......##....
##.........##...
##.........##...
##.........##...
##.........##...
##.........##...
.##.......##....
.###.....###....
..##########....
....#####.####..
...........####.
............####
.............##.
""",
    12: """
...####.....
.##....##...
.#......#...
#........#..
#........#..
#........#..
#........#..
.#......#...
.##....###..
...####.###.
.........###
..........#.
""",
    10: """
..####....
.#....#...
#......#..
#......#..
#......#..
#......#..
.#....#...
..######..
.......##.
........##
""",
}


def at(side):
    grid = next(g for g in GRIDS if side % g == 0)
    rows = GRIDS[grid].split()
    assert len(rows) == grid and all(len(r) == grid for r in rows)
    small = Image.new("RGBA", (grid, grid))
    small.putdata([ORANGE if c == "#" else (0, 0, 0, 0) for row in rows for c in row])
    return small.resize((side, side), Image.NEAREST)


if __name__ == "__main__":
    icons = [at(s) for s in SIZES]
    out = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "assets", "WSR.ico")
    icons[-1].save(out, sizes=[(s, s) for s in SIZES], append_images=icons[:-1])
    print("ico", SIZES)
