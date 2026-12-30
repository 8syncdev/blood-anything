# Project page

A Blood program that writes https://8syncdev.github.io/blood-anything/ with
[blood-web](https://github.com/anomalyco/blood-web). From the repository root:

```sh
(cd site && blood build -o ../target/site.exe)
target/site.exe # writes site/dist
```

The page is served from the `gh-pages` branch, which holds only the contents of `site/dist`.
