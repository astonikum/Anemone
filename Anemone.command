#!/bin/bash
# Launch the optimized workspace client without touching an existing connection.
set -eu
cd "$(dirname "$0")"
if pgrep -ix anemone >/dev/null; then
    echo "Anemone уже запущена. Текущее подключение оставлено без изменений."
    exit 0
fi
if [ ! -x target/release/anemone ]; then
    echo "Нет исполняемого файла. Подготовьте его командой cargo build --release --locked."
    exit 1
fi
export PATH="$PWD/bin:$PATH"
exec "$PWD/target/release/anemone"
