import socket,struct,subprocess,sys,time
ip=subprocess.check_output(["docker","inspect","-f","{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}",sys.argv[1]],text=True).strip()
t=[]
for _ in range(25):
    s=socket.create_connection((ip,5432),timeout=10)
    b=time.perf_counter(); s.sendall(struct.pack('!ii',8,80877103)); s.recv(1); t.append((time.perf_counter()-b)*1000); s.close()
t.sort(); print(f"{ip} round trip ms: median {t[12]:.2f} p90 {t[22]:.2f} max {t[-1]:.2f}")
