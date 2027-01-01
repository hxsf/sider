#!/usr/bin/env bash
# Render the real Cliploom panels with synthetic inputs in memory.
# No desktop session, UTM instance, or OS clipboard is used. The optional
# daily set also resolves standard local application icons without launching them.
set -euo pipefail
daily=0
if [[ ${1:-} == --daily ]]; then
    daily=1
    shift
fi
if (( $# != 1 )); then
    echo "usage: $0 [--daily] new-output-directory" >&2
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

if (( daily )); then
    export CLIPLOOM_ICON_REVIEW="$out/icons"
    export CLIPLOOM_HINT_REVIEW="$out/hints"
    export CLIPLOOM_DENSE_REVIEW="$out/two-column"
    export CLIPLOOM_CODE_REVIEW="$out/code"
    export CLIPLOOM_RETRY_REVIEW="$out/retry"
    export CLIPLOOM_CONFIRM_REVIEW="$out/confirm"
    export CLIPLOOM_ORDER_REVIEW="$out/order"
    export CLIPLOOM_SAVE_EDITOR_REVIEW="$out/save-editor"
    export CLIPLOOM_SAVING_REVIEW="$out/saving"
    export CLIPLOOM_SAVED_HISTORY_REVIEW="$out/history"
    export CLIPLOOM_MATCH_REVIEW="$out/matches"
    export CLIPLOOM_OUTPUT_REVIEW="$out/outputs"
    export CLIPLOOM_SYNTAX_REVIEW="$out/syntax"
    export CLIPLOOM_RECOVERY_REVIEW="$out/recovery"
    export CLIPLOOM_FORMAT_REVIEW="$out/formats"
    cargo test --frozen --bin cliploom -- --ignored --test-threads=1 --exact \
        offscreen::app_icons::system_gallery \
        offscreen::search::hints::export_match_ui \
        offscreen::search::hints::dense::export_dense \
        offscreen::archive::code::export_code_ui \
        offscreen::search::retry::export_retry \
        offscreen::read::replace::export_pending_replacement \
        offscreen::actions::order::export_manual_order \
        offscreen::rule_editor::save::export_save_editor \
        offscreen::rules::saving::export_saving_previews \
        offscreen::rules::saving::export_saved_histories \
        offscreen::rules::published::matches::export_match_review \
        offscreen::actions::outputs::export_three_outputs \
        offscreen::actions::syntax::export_syntax \
        offscreen::paused::recovery::export_recovery \
        offscreen::archive::formats::export_archive_formats
    for file in icons/{panel,archive,dark} hints/{compact,dense,narrow,refresh,selected,starred} \
                two-column/dense-{2,1000}-{focused,selected} \
                code/{compact,dark,narrow-delete} retry/{light,small,dark-compact,archive-small} \
                confirm/{small,compact,guest,wide}-pending order/{compact,desktop}-result \
                save-editor/compact-published saving/details-min history/narrow-archive \
                matches/actions-hits outputs/compact-{plain,processed,rich} syntax/{original,json} \
                recovery/{target-min,light-6-pause} formats/compact-limit; do
        if [[ ! -s "$out/$file.png" ]]; then
            echo "missing daily panel $file.png" >&2
            exit 1
        fi
    done
fi
printf 'Rendered in %s\n' "$out"
