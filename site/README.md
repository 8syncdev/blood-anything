# Project page

A Blood program that writes https://8syncdev.github.io/blood-anything/ with
[blood-web](https://github.com/anomalyco/blood-web). From the repository root:

```sh
(cd site && blood build -o ../target/site.exe)
target/site.exe # writes site/dist
```

`public/drop.mp4` is made ahead of time from `scene/`, which is not part of the page:

```sh
cd site/scene && npm i --no-save three@0.180.0 && BROWSER=/path/to/chrome node render.mjs
ffmpeg -framerate 30 -i fr/%03d.png -vf scale=960:720:flags=lanczos,format=yuv420p \
  -c:v libx264 -crf 30 -preset veryslow -movflags +faststart ../public/drop.mp4
```

The page is served from the `gh-pages` branch, which holds only the contents of `site/dist`.
