"""用 Wi-Fi 更新 S31 韌體：python tools/ota.py 板子IP 配對碼 esp32_s31_waker.bin（配對碼在板子主頁上）"""
import http.client, json, pathlib, sys, time


def call(ip, code, method="GET", body=None, timeout=90):
    c = http.client.HTTPConnection(ip, 80, timeout=timeout)
    try:
        c.request(method, "/update", body, {"X-Code": code})
        r = c.getresponse()
        return r.status, json.loads(r.read())
    finally:
        c.close()


def main():
    if len(sys.argv) != 4:
        raise SystemExit(__doc__)
    ip, code, data = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]).read_bytes()
    status, old = call(ip, code, timeout=8)
    if status != 200:
        raise SystemExit(f"板子不接受：{old.get('msg')}")
    print(f"目前 {old['version']}（{old['built']}，{old['slot']}），送出 {len(data) // 1024} KB…")
    t = time.time()
    status, r = call(ip, code, "POST", data)
    if status != 200:
        raise SystemExit(f"更新失敗（原本的韌體沒有變）：{r.get('msg')}")
    print(f"寫入完成，{time.time() - t:.0f} 秒；等板子重開並確認…")
    end = time.time() + 240
    while time.time() < end:
        time.sleep(3)
        try:
            _, new = call(ip, code, timeout=5)
        except (OSError, http.client.HTTPException, ValueError):
            continue
        if new["slot"] == old["slot"]:
            raise SystemExit("板子退回原本的韌體，新的沒有通過開機確認")
        if not new["pending"]:
            print(f"完成：{new['version']}（{new['built']}，{new['slot']}）")
            return
    raise SystemExit("等不到板子回來")


if __name__ == "__main__":
    main()
