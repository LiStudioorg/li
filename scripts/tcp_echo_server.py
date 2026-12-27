#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""本机 TCP 回显服务：绑定 127.0.0.1:0（自动选端口），把端口写入 argv[1] 指定文件。
用法：python3 scripts/tcp_echo_server.py <port_file> [--max-conns N]
收到 SIGTERM/SIGINT 或达到最大连接数后退出。每个连接循环读取并把收到的字节原样回写。
"""
import os
import signal
import socket
import sys

def main():
    if len(sys.argv) < 2:
        print("用法：tcp_echo_server.py <port_file> [--max-conns N]")
        return 2
    port_file = sys.argv[1]
    max_conns = 0
    if "--max-conns" in sys.argv:
        max_conns = int(sys.argv[sys.argv.index("--max-conns") + 1])
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", 0))
    srv.listen(8)
    port = srv.getsockname()[1]
    tmp = port_file + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        f.write(str(port))
    os.replace(tmp, port_file)  # 原子写入，避免调用方读到空文件
    stop = {"v": False}
    def _stop(_sig, _frm):
        stop["v"] = True
    signal.signal(signal.SIGTERM, _stop)
    signal.signal(signal.SIGINT, _stop)
    srv.settimeout(0.2)
    conns = 0
    while not stop["v"]:
        try:
            c, _ = srv.accept()
        except socket.timeout:
            continue
        conns += 1
        c.settimeout(2.0)
        try:
            while True:
                data = c.recv(4096)
                if not data:
                    break
                c.sendall(data)
        except OSError:
            pass
        finally:
            c.close()
        if max_conns and conns >= max_conns:
            break
    srv.close()
    return 0

if __name__ == "__main__":
    sys.exit(main())
