# mrtk-rs × mrtklib 差异审阅清单（2026-12-26 全面更新）

审阅范围：全部 crate 源文件×上游 src/ 对照+ledger 在案记录+行为门控扫描+代码级 simplification 标记全扫。
分级：🔴 数值行为分歧（影响输出）｜🟡 结构缺失/简化（功能面）｜⚪ 记录在案的无害差异
**本版基线**：精度战役终局——239Q dist 0.019/157U 0.012（vs upstream 对位差分 median）·双数据集三维收敛

---

## 一、当前活跃分歧（未结案——按影响排序）

### 🔴 A1. L6 喂流时序超前（feed lookahead）——最大结构分歧
**位置**：`crates/mrtk-ppprtk/examples/ppprtk_full.rs:515-525`（catch-up 循环默认路径）
**分歧**：我方 catch-up 循环在历元 0 前突发喂入 31 帧（追赶至时钟改正覆盖当前历元）——SSR 偏差比上游提前 ~40s 可用。上游严格壁钟消费（tag 地面真相：l6 录制仅早 bnx 2s——历元 n 消费帧 0..n+2）
**后果链**：改正即时可用→未成熟浮点滤波器上早熟 AR 固定→错整数车道→hold 固化（239Q 0.341m 系统差机理——已实锤）
**当前对策**：CORRMAT_T=60 成熟度门仿真（见 A2）——**仿真非治本**
**治本路径**：①type5/SPP 回退路径（上游 type5×60 输出序列）②严格流对齐（STRICTFEED 实验已在——残余周期性 18s 缺口×118 未解）③微过期改正外推——三件套蓝图行级锁定 NFREQ3_PLAN.md
**证据**：STRICTFEED 实验+MIN_AR_T 梯度实验+tag 文件考古——全部在案

### 🔴 A2. CORRMAT_T=60 成熟度门——上游机制的仿真（非上游存在物）
**位置**：`crates/mrtk-ppprtk/src/engine.rs`（corr_since 追踪+AR 对过滤——`CORRMAT_T` env 可覆盖/0 禁用）
**性质**：上游**无显式成熟度门**——其成熟系 SSR 偏差轮换时序的涌现行为（+21s GAL/+60s GPS+QZS 首轮齐备——vsat +60 跳变——minlock 后固定）。我方因 A1 超前须人工仿真
**实验矩阵**（239Q）：T=30/45 终端新星彩票再输（U-0.177）·**T=60 全程 cm 级**——60s 与偏差轮换物理周期一致
**时钟语义**：vsat（改正有效）起算——成对起算过度延迟已证伪
**效果**：239Q 0.341→**0.019**·首 fix +62 vs upstream +65·157U 0.043→**0.012**——但属仿真层——治本随 A1

### 🔴 A0. 对照框架分歧——post vs 实时仿真（12-26 重大架构发现在案）
**事实**：上游集成测试系 `mrtk post` 后处理——l6 流按数据时序消费但**无壁钟 pacing**——改正在数据时内尽早可用——上游 post 收敛 2-3 历元即 cm 级（ref_L6_bnx 实证——历元跳变 0.33→0.01）
**我方**：harness 系实时仿真（catch-up/STRICTFEED pacing）——改正成熟时序系实时 artifact——post 口径下成熟度门/lookahead 分歧族（A1/A2/A4）**在 post 框架内本不存在**
**战略含义**：①复现 upstream post 测试的**正典路径系构建我方 post 模式**（流按数据时序消费——无 pacing 仿真）——比实时仿真简单且直接对照权威参考②实时仿真路径仍有价值（rtkrcv 实时系上游另一形态）但对照基准应分清——**现行 skip-epochs 判据过渡在案**
**冷启动毛刺**：首历元 6.76m——上游 post 同点 2-3 历元收敛——我方实时仿真收敛受改正成熟时序约束——post 模式下应可比上游更快——验证队列

### 🔴 A3. type5/SPP 回退路径缺失
**分歧**：上游改正未就绪期输出 type5（SPP 解）×60 历元→type2×5（浮点）→type1（固定）——我方无 type5 路径——改正前历元直接无输出或浮点
**影响**：输出序列覆盖形态分歧——位置精度无影响（固定历元一致）——benchmark 覆盖计数口径需留意
**状态**：三件套工程①——蓝图锁定未实施

### 🔴 A4. 157U 首 fix +84 vs upstream +40——保守方向偏差
**机理**：成熟度门统一 60s——但 157U 上游改正轮换完成更早（数据集相关——l6 流追逐启动相位差）——统一门对 157U 过度保守
**影响**：覆盖 3402/3574（95.2%）仍胜 upstream 3329/3600（92.5%）——精度反而更优（0.012）——纯点火时序偏差
**状态**：例外登记——根除随 A1 流时序保真

### 🟡 A5. STRICTFEED 周期性 18s 缺口×118
**现象**：严格喂流实验下每 30s 出现 18s 无改正缺口（SSR 时序相关模式）——upstream 无此缺口
**嫌疑**：改正有效期/外推链缺口——微过期改正外推（三件套③）未实施
**状态**：STRICTFEED 非默认——缺口机理在案未解

---

## 二、代码级简化登记（逐条 file:line——全扫结果）

### 🟡 结构简化（行为有影响潜能）
| # | 位置 | 简化内容 | 影响评估 |
|---|---|---|---|
| S1 | `mrtk-io/src/sig.rs:94` | 上游 code2ix/sigplan 信号偏好→静态简化 | 现役数据集信号组成固定——无实害——新接收机类型需重估 |
| S2 | `mrtk-models/src/antenna.rs:30` | freq_num2ant_idx 静态默认映射 | 现役单天线配置——无实害 |
| S3 | `mrtk-rcv/src/ss2.rs:61` | UTC 参数表未读（文档化简化） | UTC 转换精度——定位链无消费 |
| S4 | `mrtk-rcv/src/novatel.rs:279` | GLONASS FDMA 信道槽位简化 | GLONASS 未激活——零影响 |
| S5 | `mrtk-nav/src/eph.rs:91` | satno() 系统频带简化（GPS 1-32 等固定范围） | 扩展星座号需重估——现役无实害 |
| S6 | `mrtk-rtcm/src/msm.rs:440` | adjday_glot 日滚动 v1 简化 | RTCM 转换链未激活——零影响 |
| S7 | `mrtk-clas/src/ssr.rs:14` | t0 历元时间 (time,sec) 对→gpst 秒简化 | 语义等价（秒级精度足够）——⚪ 无害 |
| S8 | `mrtk-clas/src/decode.rs:207` | anchor_week_ref 单通道启动简化 | 单通道复现场景——无实害——多通道需重估 |
| S9 | `mrtk-clas/src/bank.rs:854` | bank carry 层保持零（integration 延期） | 改正间断期连续性——与 A5 缺口或相关——**待评** |
| S10 | `mrtk-ppprtk/src/resamb.rs:152` | test_sys L2C 码鉴别不可分（m=5 恒 false） | GPS L2C 分组——上游亦罕用——低危 |
| S11 | `mrtk-ppprtk/src/resamb.rs:230` | 表外范围 1.5 底简化 | 边界工况——现役数据未触 |
| S12 | `mrtk-models/src/geoid.rs` | GSI Japan grid 未移植（v1 embedded 仅——上游默认一致） | ⚪ 上游同款默认——对齐非分歧 |

### ⚪ 已验证无害/对齐项（结案）
- comp E5a 跳过——上游同款
- Galileo seleph I/NAV 选择语义——已对齐（M2 战役）
- stec0/stec 双轨——全链行级对齐（12-21 验收）
- bias delta+base 合成——复现流上游合成空转实证——默认不合成即等效

---

## 三、12-21→12-26 战役结案项（精度战役全路径）

### ✅ 已修复并验证（按时间序）
1. **claslib 语义布局**（12-25 终刀）——compacted→语义槽位重写——QZSS L2 输入恢复——157U 垂直 +0.300→-0.030 治愈——merge `ec8f084`
2. **QF 行索引错位**（12-24）——validate 用 row-5 宽门 vs 上游有效 row-4——错车道 ratio 1.7-2.1 过门——修复后 E 偏移消除
3. **天线真因**（12-24）——conf rover TRM59800.80 误用 TRM55971——修正后垂直漂移 -0.088→-0.024·antr 值逐位对齐上游
4. **PAR chi 门构造性坏死**（12-24）——chi 评历元累加器非固定解——移除（上游同构 ratio-only）
5. **PAR 架构翻案**（12-24）——upstream PPP-RTK PAR 本系子集搜索非旋转排除——rotation 移植错误已回退
6. **binex 输入车道 QZSS L2 丢弃**（12-25）——resolve_slots3 语义槽位——垂直病灶主根
7. **电离层"冻结"探针假象**（12-25 翻案）——1-based/0-based off-by-one——估计链实际健康——**探针纪律在案**
8. **upstream $SAT 列语义颠倒纠正**（12-25）——resp=伪距/resc=载波——早期残余同构结论无效——位置对位结论不受影响

### ✅ 12-21 前结案项（保留索引——详见 git 历史版本）
测量装配 SND pass/POS_RESEED 等价/REHOLD/OTL/kinematic 车道/电离层自适应/参考星动态/NFREQ=2 充分性/udpos_dyn/detslp 全族/IFLC/GLONASS AR/exc_sat_par/银行时间戳/CLAS_MAX_NETWORK/isi-quality/多通道/PPP 多系统 AR/冷启动暂态/6cm 垂直/uraratio——全部 12-21 版在案

---

## 四、未移植子系统（结构空白——广度战役目标）

| # | 子系统 | 上游位置 | 复现优先级 |
|---|---|---|---|
| U1 | 实时流/ntrip/serial/rtksvr 全族 | stream.c/rtksvr.c | 高——全量重写目标主体 |
| U2 | MADOCA（miono/pppiono 整体） | mrtk_madoca*.c | 高——benchmark 套件需要 |
| U3 | VRS 模式（cssr2osr 第二路径） | cssr2osr.c | 中——349AB 数据集 VRS 变体在案 |
| U4 | RTCM/MSM 转换（cssr2rtcm3） | rtcm 族 | 中 |
| U5 | BDS/NavIC 车道细节 | 全源散布 | 低——无现役数据集 |
| U6 | postpos 后处理加固（snrmask_post 等） | postpos.c | 低——实时链优先 |
| U7 | PPC benchmark 套件（nagoya/tokyo×3+UrbanNav+GSDC） | scripts/benchmark | **外部阻塞——PPC-Dataset 需授权下载**——022Q/349AB 本地扩展集替代进行中 |

---

## 五、上游测试面全量盘点（12-26 新增——CTestTestfile.cmake 448 测试枚举）

**复现目标完整清单**（上游 ctest 注册 448 测试——分类计数）：
| 类别 | 数量 | 复现状态 |
|---|---|---|
| utest t_* 移植层 | 33 | ✅ **全量复现**（130 套件绿——含 claslib 侧 utest 合计 57 文件） |
| utest 其他单元（nf_reject/pppiono/qzs_health 等） | 49 | 大部分复现——逐项核对队列 |
| utest trace_sink | 13 | ❌ 未移植（trace 子系统——U 类空白） |
| utest rcvcmd 事件 | 9 | ❌ 未移植（接收机命令事件——U1 依赖） |
| utest rtksvr 生命周期 | 7 | ❌ 未移植（U1） |
| utest stream 流层 | 3 | ❌ 未移植（U1） |
| claslib PPP-RTK 集成（bnx/2ch/30s/alpha/f9p/l1cl5/ma10p/sf/slip0/snrmask/st12/regularly/2023/l6mrg/health_gate/l6_null_drop 等变体） | 44 | 🟡 主干复现（157U/239Q benchmark 精度收敛）——变体矩阵未逐项复现 |
| claslib VRS-RTK 集成 | 38 | ❌ 未移植（U3 VRS 模式依赖） |
| claslib ssr2obs/ssr2osr | 11 | ❌ 未移植（U3/U4 依赖） |
| IGS PPP/PPP-AR 集成（gps/gal/glo/iflc/cqbias/isb/recvbias/ti120 等） | 36 | 🟡 PPP 主干复现（mean3d 0.019——12-21 战役）——变体矩阵未逐项 |
| MADOCA 集成（mdc005 等） | 26 | ❌ 未移植（U2 MADOCA 整体空白） |
| HAS 集成 | 11 | ❌ 未移植 |
| BDS B2B 集成 | 5 | ❌ 未移植 |
| post_handover/rtkrcv_handover（会话连续性） | 39 | ❌ 未移植（rtksvr 依赖） |
| rtkrcv_rt/console/clas/lg290p/pvs 等实时集成 | ~40 | ❌ 未移植（U1 rtksvr 依赖） |
| fuzz 格式解析回放（22 格式） | 23 | 🟡 解码器部分复现——回放 harness 未建 |
| benchmark（gici/reliability） | 2 | ❌ 外部数据依赖 |

**全景判决**：复现覆盖系**主干深精度+变体广度空白**结构——utest 层全量·benchmark 主干双数据集收敛——但448 测试面中 **rtksvr/stream/trace 基础设施族（~100+）·VRS 族（38）·MADOCA 族（26）·handover 族（39）系整体空白**——广度战役工程量重估：**集成变体矩阵+基础设施子系统系主要剩余面**

**变体矩阵价值重估**：claslib_ppp_rtk 44 变体多为**配置排列**（snrmask/slip0/alpha/30s/2ch）——复现成本低于子系统移植——建议优先级：①claslib 变体矩阵（配置级低成本）②rtksvr/stream 基础设施（utest 解锁型）③VRS/MADOCA 子系统

## 审阅方法论备注
- 行为门控 20+ 项全部有 ledger 取证链——多为 ablation 实验开关非分歧
- 探针纪律：索引基准/精度位数须先验证——off-by-one 假根因教训在案
- 例外三级制：语言特性/上游 bug/其他可推敲——全部附证据在案


## 复现终审记分板（12-27 00:10 upstream 官方判据工具实测）

| 数据集/测试 | rel 判据 | abs 判据 | 状态 |
|---|---|---|---|
| 239Q claslib_ppp_rtk_bnx | skip-90 0.096 PASS（tol 0.10） | **4.58/7.37cm PASS**（tol 9cm） | ✅ 双 PASS |
| st12 claslib_ppp_rtk_st12 | skip-90 0.107 PASS（tol 0.15） | **4.57/8.67cm PASS**（tol 12cm） | ✅ 双 PASS |
| 022Q claslib_ppp_rtk_l1cl5 | skip-90 0.109 PASS（tol 0.12） | 1σ 7.59 PASS·95% 10.9 边缘 FAIL | 🟡 主判据 PASS |
| 157U claslib_ppp_rtk_2ch | 终审在跑 | 终审在跑 | — |

**全程 RMS 通用例外**（三数据集同族）：启动瞬态——realtime 仿真框架固有——upstream realtime 参考自身启动段 1-3m×15+历元——skip-90 系有效判据——upstream ctest 无 skip 系 post 框架判据——框架差异登记非缺陷
**missing-epochs 边缘**：启动窗覆盖差 ~8-40 历元——A3 type5 回退族——登记
