#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
# SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

# Start of the Docker image: the agent runs as the unprivileged "bageo" user.
#
# Started as root (the default): the data folder is handed to "bageo" first,
# because images before this one ran as root and left root-owned files there.
# That runs only when something there belongs to another user, and it does not
# follow links. Then root is dropped for good before the agent starts.
#
# Started with --user (or "user:" in compose): runs as that user, nothing is
# changed; that user must be able to write the data folder.
set -eu

if [ "$(id -u)" = "0" ]; then
    data="${CALLS_DATA_DIR:-/data/calls}"
    mkdir -p "$data"
    if [ -n "$(find "$data" ! -user bageo -print -quit 2>/dev/null)" ]; then
        echo "bageo: giving $data to the bageo user (once, after an update)" >&2
        chown -R -P -h bageo:bageo "$data" \
            || echo "bageo: could not change the owner of $data; the agent may not be able to save" >&2
    fi
    exec setpriv --reuid=bageo --regid=bageo --init-groups --no-new-privs -- "$@"
fi

exec "$@"
