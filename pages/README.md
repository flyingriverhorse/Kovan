# The website

`kovan.skyulf.com`, as plain HTML, CSS and JavaScript: nothing to build. To see it, serve this folder
(`python -m http.server -d pages`) and open the address it gives.

- `index.html`: the text. `style.css`: the look. `site.js`: the desktop that comes apart while you scroll, and the three modes.
- `img/`: the pictures of Kovan come from the program with a scripted test model; the honeycomb was made in Blender.
- `fonts/`: Host Grotesk and Inter, both under the SIL Open Font License, served from here so that a visit is told to no one else.

`.github/workflows/website.yml` puts it online on each push to `main` that changes it, once the repository variable
`PAGES_ENABLED` is `true` (or by hand: Actions > Website > Run workflow). GitHub needs *Settings > Pages > Deploy from a
branch > gh-pages*, and the domain a `CNAME` record from `kovan` to `flyingriverhorse.github.io`.
