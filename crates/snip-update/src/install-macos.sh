pid=$1
target=$2
payload=$3
backup=$4
ready=$5
result=$6
identity_changed=$7
reset_tool=$8
open_tool=$9
accessibility_granted=${10:-no}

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

printf ready > "$ready" || exit 1
count=0
while kill -0 "$pid" 2>/dev/null; do
    count=$((count + 1))
    [ "$count" -lt 60 ] || exit 1
    sleep 1
done

if mv "$target" "$backup" && mv "$payload" "$target"; then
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
        exit 0
    fi
    mv "$target" "$payload.failed"
fi

[ ! -e "$backup" ] || mv "$backup" "$target"
printf failed > "$result"
"$open_tool" "$target"
