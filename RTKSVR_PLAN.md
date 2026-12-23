# rtksvr/stream 子系统实施规格（2026-12-23 侦察定稿）

## upstream 测试面（~42 rtkrcv 族测试——最大剩余面）

| 族 | 测试数 | 数据/配置 | 判据 |
|---|---|---|---|
| console 控制系 | 4 | status_rtcm/console_slots/reset/stop | TCP 控制台协议行为 |
| rtkrcv_rt 基线 | 2+check | MALIB SBF 回放 x10·conf/malib/rtkrcv.toml | 行数 ≥90% 参考+fix 率+位置 |
| rtkrcv_rt_clas 族 | ~10 | CLAS L6 回放·2ch/merge/sf1gap/rtcm3 变体 | abs/sat_usage/nsat 多判据 |
| rtkrcv_rt_empty_epoch/dgs | 4 | 边界/MA-10P DGS | 行为断言 |
| rtkrcv_has/b2b/pvs 族 | ~9 | HAS/B2b/PVS 改正流回放 | 同族判据 |

## 关键机理（upstream run_rtkrcv_test.sh+rtkrcv.c 采收）
1. **文件流回放**：speed=x10 wall-clock pacing——观测/改正流按时间戳乘以速率回放——引擎消费系真实实时调度（非 post 预加载）
2. **工作目录隔离**：每 run 独立 cwd——rtkrcv.nav 读写竞态规避
3. **conf 补丁机制**：输出路径/回放速度/toml overrides 注入临时 conf
4. **控制台**：TCP 端口（52003-52027 host-wide）——status/reset/stop/slots 命令协议
5. **判定**：输出稳定（10s idle）或 timeout 300s——行数 ≥90% 参考

## 我方现状
- mrtk-rtksvr 228 行+mrtk-stream 700 行——**fidelity 骨架**（结构体布局移植）——行为接线零
- 引擎层全熟（ppprtk/rtk/spp 消费侧验证充分）——缺的是**实时调度壳**
- ppprtk_full harness 的 epoch-stepping 循环系 rtksvr 循环的逻辑等价物（预加载版）——移植路径清晰

## 分期实施

### P1——文件流回放核心（行为骨架）
目标：单流 obs 回放→引擎→pos 输出，wall-clock pacing 可配置
1. stream file 读取+时间戳提取（binex/rinex 流解析复用 mrtk-rcv）
2. rtksvr 主循环：stream 轮询→decode→obs 入队→引擎解算→sol 输出（upstream rtkrcv 主循环语义）
3. playback_speed 实装（tickget pacing——sleep 到目标壁钟）
4. conf 加载（toml——mrtk-opt 已有）
验收：239Q 数据回放产出 pos——与 post 车道一致性粗对照

### P2——多流同步+改正流
1. obs+corr 双流时间对齐（L6/CLAS 流——mrtk-clas decode 已在）
2. 多 channel（2ch merge 变体前提）
验收：rtkrcv_rt_clas 等价物——upstream 参考判据对照

### P3——控制台协议+输出管理
1. TCP console server（status/reset/stop/slots——rcvcmd.rs 骨架已有）
2. .stat 输出+小时切档+NMEA 流
验收：console 四测试等价物

### P4——测试矩阵+判据对齐
逐族复现：clas 族→has/b2b/pvs（解码器已在）→empty/dgs 边界

## 风险与纪律
- wall-clock pacing 测试对宿主负载敏感（upstream 自身 flaky——文档明判）——判据复现须容忍时序噪声
- 引擎行为已由 post 车道验证——rtksvr 增量价值在**实时调度语义**（缓冲/延迟/过时改正处理）——非数值精度新信息
- 不改引擎数值行为——调度壳纯新增

## 价值评估（诚实）
60 测试覆盖面上最大单项，但引擎数值已验证——实时语义的 fidelity 复现系主要增量。工作量预估 3-5 满产能窗口（P1 1 窗口·P2 1-2·P3 1·P4 1）。
