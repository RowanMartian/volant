# The launch film

The film and the clips on Volant's website, as code. Every frame is drawn on a canvas in Node with the same jet the
website flies (`docs/launch/flight.js`), and the music is synthesised by `score.py`. Nothing here is part of the app.

| | |
| --- | --- |
| `film.js` | The film: 88 seconds, a chapter at a time. `draw(ctx, t)` is the picture at `t` |
| `clips.js` | The four loops of the app at work, made from real captures in `shots/` with the pointer and movement added |
| `score.py` | The music, 120 beats a minute, so a bar is two seconds and scenes change on one |
| `render.js`, `render.sh` | Frames, at 60 a second with motion blur from several moments per frame |
| `encode.sh`, `encode-clips.sh` | The files the website serves |
| `fonts/` | Mona Sans, under the SIL Open Font License (`OFL.txt`) |

```
npm install --prefix /tmp/film @napi-rs/canvas
export NODE_PATH=/tmp/film/node_modules
python3 score.py /tmp/film/score.wav                          # needs numpy
./render.sh /tmp/film/pieces                                  # 2560 × 1440, a while; can be stopped and resumed
./encode.sh /tmp/film/pieces /tmp/film/score.wav ../docs/launch
./encode-clips.sh ../docs/launch
node render.js sheet /tmp/film/sheet.png 4 8 12.5             # a few moments, to look at
```

## The numbers in it

All measured: the table by `scripts/bench` on GitHub's Apple M1 machines, the rest by loading the same pages in WebKitGTK
alone and in WebKitGTK with Canard. If they change, change them here, in `film.js`, and on the website.

| | Volant | Chrome | Firefox | Safari |
| --- | --- | --- | --- | --- |
| App on disk | 7 MB | 756 MB | 530 MB | 29 MB |
| Launch to window, median of the eight builds since December 24 | 0.33 s | 0.87 s | 1.81 s | 2.66 s |

- Eight news and technology front pages: 1,842 requests with the engine alone, 990 with Canard.
- Six heavy pages in tabs with a 1.5 GB limit: 3.4 GB, then 0.9 GB.
- 132,682 network rules from uBlock Origin's default lists.
