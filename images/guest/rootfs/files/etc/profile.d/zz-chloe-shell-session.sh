# In the persistent shell sessions that guest-agent keeps (CHLOE_SHELL_SESSION=1), mark the end
# of each command with OSC 133 (D;<exit code>) so that guest-agent can report its exit code.
# The file sorts last so that this hook runs first and still sees the command's exit status
# (mise's hook, added before, keeps the status too).
if [ -n "${BASH_VERSION:-}" ] && [ "${CHLOE_SHELL_SESSION:-}" = 1 ]; then
    case $- in
    *i*)
        __chloe_command_done() {
            local status=$?
            printf '\033]133;D;%s\007' "$status"
            return "$status"
        }
        PROMPT_COMMAND="__chloe_command_done${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
        ;;
    esac
fi
