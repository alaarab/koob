"""Puts the Koob page and the React page side by side in one file, with buttons that race them."""
import pathlib, re, sys
koob, react, out = map(pathlib.Path, sys.argv[1:])
j = (koob / "index.html").read_text()
code = re.search(r"<script>(.*)</script>", j, re.S)[1].replace('getElementById("page")', 'getElementById("koob")')
r = next((react / "assets").glob("*.js")).read_text().replace("</script", "<\\/script")
# The minifier writes texts with any of the three quotes.
r, n = re.subn(r"getElementById\(([`\"'])page\1\)", 'getElementById("react")', r)
assert n == 1
page = pathlib.Path(__file__).with_name("race.html").read_text()
out.write_text(page.replace("{{KOOB}}", "(() => {" + code + "})();").replace("{{REACT}}", r))
