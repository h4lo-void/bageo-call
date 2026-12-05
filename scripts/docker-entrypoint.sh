#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
# SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

# Start of the Docker image: the agent runs as the unprivileged "bageo" user.
#
# Started as root (the default): images before this one ran as root and left
# root-owned files in the data folder. Only those are handed to "bageo": files
# of root, on the data folder's own file system (no other mounts below it),
# links changed themselves and never followed. Files of any other user are left
# as they are. Then root is dropped for good before the agent starts.
#
# Started with --user (or "user:" in compose): runs as that user, nothing is
# changed; that user must be able to write the data folder.
set -eu

if [ "$(id -u)" = "0" ]; then
    data="${CALLS_DATA_DIR:-/data/calls}"
    mkdir -p "$data"
    if [ -n "$(find "$data" -xdev -user 0 -print -quit 2>/dev/null)" ]; then
        echo "bageo: giving root's files in $data to the bageo user (once, after an update)" >&2
        find "$data" -xdev -user 0 -exec chown -h bageo:bageo {} + \
            || echo "bageo: could not change the owner of some files in $data" >&2
    fi
    if [ -n "$(find "$data" -xdev ! -user bageo -print -quit 2>/dev/null)" ]; then
        echo "bageo: $data has files of another user, left as they are; if the agent cannot save, start the container with --user set to that user" >&2
    fi
    exec setpriv --reuid=bageo --regid=bageo --init-groups --no-new-privs -- "$@"
fi

exec "$@"
