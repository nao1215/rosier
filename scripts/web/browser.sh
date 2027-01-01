#!/usr/bin/env bash
set -euo pipefail
mkdir fonts
mkdir -p profile/Default
echo '{"translate":{"enabled":false},"translate_blocked_languages":["ja"],"intl":{"accept_languages":"ja"}}' > profile/Default/Preferences
ln -s "$ROSIER_FONT" fonts/
cat > fonts.conf <<XML
<fontconfig><dir>$PWD/fonts</dir><cachedir>$PWD/cache</cachedir>
<match><edit name="family" mode="prepend"><string>Noto Sans CJK JP</string></edit></match>
</fontconfig>
XML
export FONTCONFIG_FILE=$PWD/fonts.conf
printf "%s" "$XDG_RUNTIME_DIR" > runtime
status=0
"${CHROME:-google-chrome}" --ozone-platform=x11 --user-data-dir="$PWD/profile" \
    --no-first-run --no-default-browser-check --disable-background-networking \
    --disable-sync --disable-infobars --disable-translate \
    --disable-extensions --password-store=basic --remote-debugging-port=0 \
    --lang=en-US --accept-lang=ja --force-device-scale-factor=1 --force-color-profile=srgb \
    --use-gl=angle --use-angle=swiftshader --enable-unsafe-swiftshader \
    --kiosk --app="$ROSIER_URL/" 2>chrome.log || status=$?
# kago shows the end of this output when the window never comes.
if [[ $status != 0 ]]; then
    tail -n 40 chrome.log >&2
fi
exit "$status"
