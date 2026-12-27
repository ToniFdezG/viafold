# Source from the repository root. Respect existing compiler and SDK choices.
if ! command -v cargo >/dev/null 2>&1 && [ -f "$HOME/.cargo/env" ]; then
    . "$HOME/.cargo/env"
fi
if [ "$(uname -s)" = Darwin ] && [ -z "${SDKROOT:-}" ]; then
    developer=$(xcode-select -p)
    # Command Line Tools can contain a newer SDK than their bundled linker.
    # Prefer the default symlink from the active tools in that configuration.
    if [ -d "$developer/SDKs/MacOSX.sdk" ]; then
        export SDKROOT="$developer/SDKs/MacOSX.sdk"
    fi
fi
