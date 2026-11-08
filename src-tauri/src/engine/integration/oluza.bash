# OLUZA Shell integration for bash (Git Bash and WSL).
# Started with `bash --rcfile <this file> -i`. Reads the user's startup files the
# way a login shell would, then marks prompts and commands with OSC 133 so tabs
# can show a command's status. It prints nothing visible.
# The app rewrites this file; edits are lost.
[ -r /etc/profile ] && . /etc/profile
if [ -r ~/.bash_profile ]; then
    . ~/.bash_profile
elif [ -r ~/.bash_login ]; then
    . ~/.bash_login
elif [ -r ~/.profile ]; then
    . ~/.profile
elif [ -r ~/.bashrc ]; then
    . ~/.bashrc
fi

if [ -z "${__oluza_integration-}" ]; then
    __oluza_integration=1

    __oluza_before() {
        local status=$?
        printf '\033]133;D;%s\007\033]133;A\007' "$status"
        return "$status"
    }

    # A prompt command may rebuild PS1 each time, so the mark is added after it.
    __oluza_after() {
        local status=$?
        case "${PS1-}" in
        *'133;B'*) ;;
        *) PS1="${PS1-}"'\[\033]133;B\007\]' ;;
        esac
        return "$status"
    }

    if [[ "$(declare -p PROMPT_COMMAND 2>/dev/null)" == "declare -a"* ]]; then
        PROMPT_COMMAND=(__oluza_before "${PROMPT_COMMAND[@]}" __oluza_after)
    else
        # Newlines, since the user's command may end with `;`.
        PROMPT_COMMAND="__oluza_before"$'\n'"${PROMPT_COMMAND-}"$'\n'"__oluza_after"
    fi
    PS0="${PS0-}"$'\033]133;C\007'
fi
