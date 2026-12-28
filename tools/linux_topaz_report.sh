#!/bin/sh
# Run on Topaz Linux. No MAC, IMEI, IMSI, SSID, contacts or sensor streams.
set -eu
cd "$(dirname "$0")"
printf 'Linux %s %s\n' "$(uname -r)" "$(uname -m)"
for rp in /sys/class/remoteproc/remoteproc*; do
    [ -r "$rp/name" ] && [ -r "$rp/state" ] || continue
    printf 'remoteproc %s %s\n' "$(cat "$rp/name")" "$(cat "$rp/state")"
done
# Snapshot only. Never mount debugfs, enable clocks or start a remoteproc.
for file in /sys/kernel/debug/pm_genpd/pm_genpd_summary /sys/kernel/debug/clk/clk_summary; do
    if [ -r "$file" ]; then
        awk '$1 ~ /^(lpi_cx|lpi_mx|bi_tcxo|bi_tcxo_a|snoc_lpass_clk|snoc_lpass_a_clk)$/ {print "audio", $0}' "$file" || echo "audio read failed: $file"
    else
        echo "audio unavailable: $file"
    fi
done
for zone in /sys/class/thermal/thermal_zone*; do
    [ -r "$zone/type" ] || continue
    printf 'thermal %s mC=%s\n' "$(cat "$zone/type")" "$(cat "$zone/temp" 2>/dev/null || echo unavailable)"
done
for phy in /sys/class/ieee80211/phy*; do
    [ -L "$phy/device/driver" ] || continue
    printf 'wifi driver %s\n' "$(basename "$(readlink "$phy/device/driver")")"
done
for iio in /sys/bus/iio/devices/iio:device*; do
    [ -r "$iio/name" ] || continue
    printf 'iio %s\n' "$(cat "$iio/name")"
done
if command -v systemctl >/dev/null; then
    for svc in hexagonrpcd iio-sensor-proxy; do
        printf '%s ' "$svc"
        systemctl is-active "$svc" || true
    done
fi
if [ -x ./nox-qrtr-linux-arm64 ] && [ "$(uname -m)" = aarch64 ]; then
    exec ./nox-qrtr-linux-arm64
fi
echo 'QRTR skipped (requires sibling nox-qrtr-linux-arm64 on arm64)'
