#!/usr/bin/env bash
# Updates the translation files after texts changed in the code:
# writes po/tvmaxe.pot, then merges the new texts into every po/<language>.po.
#
#   scripts/update-translations.sh        # update all the languages
#   scripts/update-translations.sh de     # also start a new one: po/de.po
#
# Requires: gettext (msgmerge, msginit, msgfmt).
set -euo pipefail
cd "$(dirname "$0")/.."

TVMAXE_UPDATE_POT=1 cargo test --quiet -p tvmaxe --test translations template_is_up_to_date

if [[ $# -gt 0 && ! -e po/$1.po ]]; then
    msginit --no-translator --no-wrap --locale="$1.UTF-8" --input=po/tvmaxe.pot --output-file="po/$1.po"
fi
for po in po/*.po; do
    msgmerge --quiet --update --backup=none --no-wrap --previous "$po" po/tvmaxe.pot
    printf '%s: ' "$po"
    msgfmt --check-format --check-domain --statistics --output-file=/dev/null "$po"
done
