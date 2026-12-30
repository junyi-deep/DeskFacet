pid=$1
target=$2
stage=$3
ready=$4
result=$5
identity_changed=$6
reset_tool=$7
open_tool=$8
accessibility_granted=${9:-no}

# Use literal relative names in the private staging directory. Never follow a
# link or repurpose an old backup, even if a helper is launched twice.
real_dir() {
    [ -d "$1" ] && [ ! -L "$1" ]
}
absent() {
    [ ! -e "$1" ] && [ ! -L "$1" ]
}
case "$target" in /*.app) ;; *) exit 1 ;; esac
case "${stage##*/}" in .deskfacet-update-?*) ;; *) exit 1 ;; esac
[ "${stage%/*}" = "${target%/*}" ] && [ "$stage" != "$target" ] &&
    [ "$ready" = "$stage/ready" ] && real_dir "$stage" && cd -P "$stage" || exit 1

can_replace() {
    real_dir "$target" && [ -w "$target" ] && real_dir "$target/Contents" &&
        real_dir ./incoming && absent ./previous-contents
}

reset_permission() {
    # tccutil runs in the logged-in user's context; root has a wider scope.
    [ "$(/usr/bin/id -u)" -ne 0 ] || return 1
    "$reset_tool" reset "$1" dev.deskfacet.desktop &
    reset_pid=$!
    count=0
    while kill -0 "$reset_pid" 2>/dev/null; do
        count=$((count + 1))
        if [ "$count" -ge 50 ]; then
            kill -KILL "$reset_pid" 2>/dev/null || :
            break
        fi
        sleep 0.1
    done
    wait "$reset_pid"
}

can_replace && absent ./ready && printf ready > ./ready || exit 1
count=0
while kill -0 "$pid" 2>/dev/null; do
    count=$((count + 1))
    [ "$count" -lt 60 ] || exit 1
    sleep 1
done

# Login items may follow the bundle's directory inode across renames. Leave
# that directory in place. A bare Contents tree is not a launchable .app.
if ! can_replace || ! /bin/mv "$target/Contents" ./previous-contents; then
    printf failed > "$result"
    if real_dir "$target" && real_dir "$target/Contents"; then
        "$open_tool" "$target"
    fi
    exit 1
fi
if real_dir ./incoming/Contents && absent "$target/Contents" &&
    /bin/mv ./incoming/Contents "$target/Contents"; then
    set -- "$target"
    status=ok
    if [ "$identity_changed" = yes ]; then
        if reset_permission ScreenCapture; then
            status=ok-screen-capture-reset
            set -- "$@" --args --screen-capture-reset=done
        else
            status=ok-screen-capture-reset-failed
            set -- "$@" --args --screen-capture-reset=failed
        fi
        ax=skipped
        if [ "$accessibility_granted" = yes ]; then
            if reset_permission Accessibility; then
                ax=done
            else
                ax=failed
            fi
        fi
        set -- "$@" "--accessibility-reset=$ax"
    fi
    printf '%s' "$status" > "$result"
    if "$open_tool" "$@"; then
        /bin/rm -rf ./previous-contents || echo "Could not remove previous contents" >&2
        exit 0
    fi
    if ! absent ./incoming/Contents || ! /bin/mv "$target/Contents" ./incoming/Contents; then
        printf failed > "$result"
        exit 1
    fi
fi

printf failed > "$result"
absent "$target/Contents" && /bin/mv ./previous-contents "$target/Contents" || exit 1
"$open_tool" "$target"
