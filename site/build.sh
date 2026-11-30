#!/usr/bin/env bash
# Writes the website to a folder: site/ as it is, the screenshots, the guide rendered from
# README.md, and api/latest from the GitHub releases. Needs gh (signed in or GH_TOKEN),
# jq and curl. Usage: site/build.sh <out dir>   (GITHUB_REPOSITORY and PUBLIC_URL set)
set -euo pipefail

out=${1:?out dir}
repo=${GITHUB_REPOSITORY:-digikala/reroute}
public=${PUBLIC_URL:-https://digikala.github.io/reroute}
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)

rm -rf "$out"
mkdir -p "$out/api" "$out/screenshots" "$out/guide/screenshots"
cp "$here"/index.html "$here"/site.css "$out"/ && cp -R "$here"/fonts "$out"/fonts
cp "$here"/screenshots/* "$out/screenshots/" 2>/dev/null || true
cp "$root"/docs/screenshots/* "$out/guide/screenshots/" 2>/dev/null || true
cp "$root/crates/reroute-app/assets/mark.svg" "$out/mark.svg" 2>/dev/null \
  || cp "$root/crates/proxyboy-app/assets/mark.svg" "$out/mark.svg" 2>/dev/null || true

# api/latest: the newest release that is a version, its change log (one change per
# line of each release's notes), its zip downloads in the shape the app reads
# (crates/*-host/src/update.rs), and its disk images for the download button.
# Drafts and pre-releases are left out.
gh api "repos/$repo/releases?per_page=100" --paginate > "$out/releases.raw.json"
jq -s 'add
  | map(select(.draft == false and .prerelease == false))
  | map(select(.tag_name | test("^v?[0-9]+\\.[0-9]+\\.[0-9]+(-[0-9A-Za-z.]+)?$")))
  | map(. + {version: (.tag_name | ltrimstr("v"))})
  # Newest first: by the three numbers, then a plain version above its pre-releases
  # (0.2.0 is newer than 0.2.0-beta), which semver also says.
  | sort_by((.version | split("-")[0] | split(".") | map(tonumber)) + [(if (.version | contains("-")) then 0 else 1 end)]) | reverse
  | if length == 0 then null else {
      version: .[0].version,
      publishedAt: .[0].published_at,
      changelog: map({
        version: .version,
        date: (.published_at | split("T")[0]),
        changes: ((.body // "") | split("\r\n") | map(split("\n")) | add
          | map(gsub("^\\s*[-*]\\s*"; "") | gsub("\\s+$"; ""))
          | map(select(. != "" and (startswith("#") | not))))
      }),
      installers: (.[0].assets
        | map(select(.name | endswith(".dmg")))
        | map({
            arch: (if (.name | test("arm64|aarch64")) then "arm64" else "x64" end),
            url: .browser_download_url,
            fileName: .name,
            size: .size,
            sha256: ((.digest // "") | ltrimstr("sha256:"))
          })),
      downloads: (.[0].assets
        | map(select(.name | endswith(".zip")))
        | map({
            arch: (if (.name | test("windows")) then
                     (if (.name | test("arm64|aarch64")) then "windows-arm64" else "windows-x64" end)
                   elif (.name | test("arm64|aarch64")) then "arm64" else "x64" end),
            url: .browser_download_url,
            fileName: .name,
            size: .size,
            sha256: ((.digest // "") | ltrimstr("sha256:"))
          }))
    } end' "$out/releases.raw.json" > "$out/api/latest"
rm "$out/releases.raw.json"
# With no release yet there is no feed: the page then links to the releases page, and
# the app's check reports that it could not read the server rather than a bad version.
if [ "$(cat "$out/api/latest")" = "null" ]; then
  echo "no release to list; the site goes up without api/latest" >&2
  rm "$out/api/latest"
fi

# The guide: the README rendered by GitHub, inside the site's frame. Image paths and
# links into the repository are pointed at the site and at GitHub.
body=$(jq -Rs '{text: ., mode: "gfm", context: $repo}' --arg repo "$repo" "$root/README.md" \
  | gh api -X POST /markdown --input - )
body=${body//docs\/screenshots\//screenshots/}
body=${body//src=\"site\/screenshots\//src=\"../screenshots/}
# Links into the repository (LICENSE, a folder) go to GitHub; anchors and addresses stay.
body=$(printf '%s' "$body" | sed -E "s#href=\"([^\"#:.][^\":]*)\"#href=\"https://github.com/$repo/blob/main/\1\"#g")
title=$(sed -n '1s/^# //p' "$root/README.md")
{
  sed -e "s|{{title}}|$title|g" -e "s|{{public}}|$public|g" -e "s|{{repo}}|$repo|g" "$here/guide-head.html"
  printf '%s\n' "$body"
  cat "$here/guide-foot.html"
} > "$out/guide/index.html"

sed -i.bak -e "s|{{public}}|$public|g" -e "s|{{repo}}|$repo|g" "$out/index.html" && rm "$out/index.html.bak"
echo "built $out: $(jq -r .version "$out/api/latest" 2>/dev/null || echo no) release listed"
