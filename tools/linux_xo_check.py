"""Offline cross-check of Topaz XO requests with the sibling Linux tree."""
import re
import subprocess as sp
from pathlib import Path
from tempfile import TemporaryDirectory

root = Path(__file__).resolve().parents[1]
linux = root.parent / "linux"
dtb = root.parent / "tapas-mainline-project/staging/kernel/sm6225-xiaomi-topaz.dtb"
pas = (linux / "drivers/remoteproc/qcom_q6v5_pas.c").read_text()
clock = (linux / "drivers/clk/qcom/clk-smd-rpm.c").read_text()
rpm = (linux / "include/linux/soc/qcom/smd-rpm.h").read_text()
tree = sp.check_output(["dtc", "-q", "-I", "dtb", "-O", "dts", dtb], text=True)
node = tree.split("remoteproc@a400000 {", 1)[1].split("glink-edge {", 1)[0]
assert 'compatible = "qcom,sm6115-adsp-pas"' in node and 'status = "okay"' in node
assert 'clock-names = "xo"' in node and re.search(r'clocks = <0x[0-9a-f]+ 0x0+>;', node)
assert re.search(r'"qcom,sm6115-adsp-pas",\s*.data = &adsp_resource_init\b', pas)
assert "proxy_pd_names" not in pas.split(" adsp_resource_init = {", 1)[1].split("};", 1)[0]
assert re.search(r'if \(!pd_names\)\s+return 0;', pas)
assert "DEFINE_CLK_SMD_RPM_BRANCH_A(bi_tcxo, QCOM_SMD_RPM_MISC_CLK, 0, 19200000, CLK_IS_CRITICAL)" in clock
# Execute the actual Linux prepare function with an enabled active-only peer.
# The common clock framework's reference counts and physical RPM are absent.
start = clock.index("static int clk_smd_rpm_set_rate_active(")
end = clock.index("static void clk_smd_rpm_unprepare(", start)
defs = "".join(re.search(r"^#define\s+" + name + r"\s+\S+", rpm, re.M)[0] + "\n"
               for name in ("QCOM_SMD_RPM_ACTIVE_STATE", "QCOM_SMD_RPM_SLEEP_STATE",
                            "QCOM_SMD_RPM_MISC_CLK", "QCOM_RPM_SMD_KEY_ENABLE"))
stub = r"""
#include <stdio.h>
#include <stdbool.h>
typedef unsigned int u32;
#define cpu_to_le32(x) (x)
#define DIV_ROUND_UP(n,d) (((n)+(d)-1)/(d))
#define max(a,b) ((a)>(b)?(a):(b))
#define mutex_lock(x) ((void)0)
#define mutex_unlock(x) ((void)0)
#define to_clk_smd_rpm(x) ((struct clk_smd_rpm *)(x))
#define rpmcc_smd_rpm 0
struct clk_hw { int unused; };
struct clk_smd_rpm_req { u32 key, nbytes, value; };
struct clk_smd_rpm {
    struct clk_hw hw;
    struct clk_smd_rpm *peer;
    unsigned long rate;
    u32 rpm_key, rpm_res_type, rpm_clk_id;
    bool enabled, branch, active_only;
};
static int qcom_rpm_smd_write(int unused, int state, u32 type, u32 id,
                              struct clk_smd_rpm_req *req, size_t size) {
    if (size != 12 || req->nbytes != 4) return -1;
    printf("%d %x %u %x %u\n", state, type, id, req->key, req->value);
    return 0;
}
"""
main = """
int main(void) {
    struct clk_smd_rpm ao = {.enabled=true, .active_only=true, .rate=19200000};
    struct clk_smd_rpm xo = {.peer=&ao, .branch=true, .rate=19200000,
        .rpm_key=QCOM_RPM_SMD_KEY_ENABLE, .rpm_res_type=QCOM_SMD_RPM_MISC_CLK};
    return clk_smd_rpm_prepare(&xo.hw);
}
"""
with TemporaryDirectory() as tmp:
    exe = Path(tmp) / "xo"
    sp.run(["cc", "-x", "c", "-", "-o", exe], input=defs + stub + clock[start:end] + main,
           check=True, text=True)
    lines = sp.check_output([exe], text=True).splitlines()
    assert lines == ["0 306b6c63 0 62616e45 1", "1 306b6c63 0 62616e45 1"], lines
    print("Topaz PAS proxy domains: 0. Linux XO prepare (simulated):", lines)
