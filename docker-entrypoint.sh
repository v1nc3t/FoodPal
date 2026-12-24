#!/bin/sh
# Runs FoodPal as the unprivileged user "foodpal" instead of root. Docker creates a missing ./data folder as root, and
# images before this one ran as root, so /data is handed over to that user first.
set -e
if [ "$(id -u)" = 0 ]; then
    chown -R foodpal:foodpal /data
    chmod 700 /data
    exec setpriv --reuid=foodpal --regid=foodpal --clear-groups -- "$@"
fi
exec "$@"
