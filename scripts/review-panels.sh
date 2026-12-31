#!/usr/bin/env bash
# Render the real Cliploom panels with synthetic inputs in memory.
# No desktop session, UTM instance, or OS clipboard is used.
set -euo pipefail
if (( $# != 1 )); then
    echo "usage: $0 new-output-directory" >&2
    exit 2
fi
umask 077
mkdir "$1"
out=$(cd "$1" && pwd -P)
cd "$(dirname "$0")/.."

export CLIPLOOM_ARTBOARD_REVIEW="$out/shelf"
export CLIPLOOM_SETUP_REVIEW="$out/setup"
export CLIPLOOM_ARCHIVE_REVIEW="$out/archive"
export CLIPLOOM_ARTBOOK_REVIEW="$out/actions"
export CLIPLOOM_TEMPLATE_ARTBOOK_REVIEW="$out/fill"
export CLIPLOOM_EDITOR_ARTBOOK_REVIEW="$out/editor"
export CLIPLOOM_LAB_ARTBOOK_REVIEW="$out/lab"
export CLIPLOOM_TEMPLATE_PAGES="$out/templates"
export CLIPLOOM_PASTE_STRIP="$out/strip"
export CLIPLOOM_PUBLISHED_REVIEW="$out/published"
export CLIPLOOM_SOURCES_REVIEW="$out/sources"
export CLIPLOOM_SEARCH_REVIEW="$out/search"
export CLIPLOOM_READ_REVIEW="$out/read"
cargo test --frozen --bin cliploom -- --ignored --test-threads=1 --exact \
    offscreen::artboard::render_ux \
    offscreen::review::export_setup \
    offscreen::archive::export_archive_ui \
    offscreen::actions::export_action_artbook \
    offscreen::fill::export_fill_artbook \
    offscreen::rule_editor::export_editor_artbook \
    offscreen::rules::lab::export_lab_artbook \
    offscreen::templates::export_desktop_template_pages \
    offscreen::rules::published::export_published \
    offscreen::artboard::export_rule_shelf \
    offscreen::sources::export_sources \
    offscreen::search::export_search \
    offscreen::read::export_read_ui

# A renamed test filter can produce a green run with missing frames.
for file in shelf/{u01,u20,record} setup/{u10,u14} archive/u05 actions/{u02,u19,u28,u31} \
            fill/{u03,u29} editor/{u06,u13,u17} lab/{u07,u21} templates/{u18,u22} \
            strip/{u11,u24} sources/{panel,windows-dark} search/{u12,u25,u37} published/u30 read/reference-{u23,u04,u26,u35}; do
    if [[ ! -s "$out/$file.png" ]]; then
        echo "missing panel $file.png" >&2
        exit 1
    fi
done
printf 'Rendered in %s\n' "$out"
