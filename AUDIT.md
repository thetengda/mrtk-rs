# [ARCHIVED] mrtk-rs × mrtklib 全仓复审（2026-12-22 快照）

> **归档警告（2026-12-25）**：本文是历史审计快照，不再代表当前代码状态。文中的行数、MADOCA/HAS/B2B/VRS“空白”、A3 fallback“缺失”、若干 future-dated “12-27” 条目和队列优先级已被后续实现推翻或重排。当前基线和队列以 `COVERAGE.md`/`TASKS.md` 为准，逐案证据以 `ledger.md` 最新条目为准。保留本文仅用于追溯当时的定罪链，不要直接引用其状态判断。
>
> 原题说明：2026-12-27 系笔误，实际提交于 2026-12-22，见 git a16df53。


## f9p 战役决胜补记（覆盖性更新——原题 12-27 同上笔误）

**根因终审**：rinex 历元小数秒（f9p .043s）在 harness 两处整秒截断——卫星/改正/潮汐错时刻计算——range-rate 投影 4-34m/星——频率无关星相关恒定指纹——**A1 家族病灶在 rinex 车道的表现形式**——修复后 fixed 103→589·水平 cm·垂直残余 +33cm（upstream 自身 +7-10·真实差分 ~25cm——深水区在案）
**PCV 静默缺失修复**：atx/blq 路径 cwd 失效——回退链落地——239Q rinex 车道 0.127→0.069 PASS——**A0/A1 相关的车道降级项愈合**——rinex 车道反超 binex
**方法学资产**：残差指纹诊断法（频率无关+星相关=几何/时标层·频率相关=测量层）——12 连平反链在 NFREQ3_PLAN.md


审阅范围：双仓全量结构对照+行为分歧+简化登记+未覆盖盘点+结构设计评估+工程卫生
分级：🔴 数值行为分歧｜🟡 结构缺失/简化｜⚪ 记录在案的无害差异
**本版基线**：四数据集 upstream 官方判据终审——239Q/st12 双 PASS·022Q/157U 主判据 PASS

---

## 〇、复审总览（双仓规模对照）

| 维度 | upstream mrtklib | mrtk-rs | 评估 |
|---|---|---|---|
| 源码结构 | 10 目录 ~60 文件 | 16 crate | crate 划分粒度合理——见 §四 |
| 核心规模 | pos+clas 主力 ~15k 行 | clas+ppprtk+spp+rtk+ppp ~15k 行 | 主干深度对等 |
| 测试 | 448 ctest | 130 套件（99 测试文件）+4 harness 数据集 | utest 层全量·集成面主干收敛 |
| 应用层 | mrtk 统一二进制 10+ 子命令 | mrtk-cli 187 行骨架 | **🔴 大缺口** |

---

## 一、当前活跃分歧（未结案——按影响排序）

### 🔴 A1. L6 喂流时序超前（feed lookahead）——最大结构分歧
**位置**：`crates/mrtk-ppprtk/examples/ppprtk_full.rs` catch-up 循环（默认路径）
**分歧**：catch-up 循环在历元 0 前突发喂入 31 帧——SSR 偏差比上游提前 ~40s 可用。上游严格壁钟消费（tag 地面真相：l6 录制仅早 bnx 2s）
**后果链**：改正即时可用→未成熟浮点滤波器上早熟 AR 固定→错整数车道→hold 固化（239Q 0.341m 系统差机理——已实锤）
**当前对策**：CORRMAT_T=60 成熟度门仿真（A2）——**仿真非治本**
**治本路径**：①A3 type5/SPP 回退②严格流对齐③微过期改正外推——三件套蓝图行级锁定
**证据**：STRICTFEED 实验+MIN_AR_T 梯度实验+tag 考古——全部在案

### 🔴 A2. CORRMAT_T=60 成熟度门——上游涌现行为的仿真层
**位置**：`crates/mrtk-ppprtk/src/engine.rs`（corr_since 追踪）
**性质**：上游**无显式成熟度门**——其成熟系 SSR 偏差轮换时序涌现（+60s 首轮齐备）。我方因 A1 超前须人工仿真
**效果**：239Q 0.341→**0.019**·157U 0.043→**0.012**——但属仿真层——治本随 A1
**T=60 物理依据**：SSR 偏差轮换周期——T=30/45 实验终端新星彩票再输实锤

### 🔴 A0. 对照框架分歧——post vs 实时仿真
**事实**：上游集成测试系 `mrtk post` 后处理——l6 流按数据时序消费但无壁钟 pacing——改正尽早可用——收敛 2-3 历元
**我方**：harness 系实时仿真——post 口径下成熟度门/lookahead 分歧族在 post 框架内本不存在
**战略含义**：复现 upstream post 测试的正典路径系**构建 post 模式求解器**——mrtk-post crate 仅 908 行骨架——见 §四-D2

### 🔴 A3. type5/SPP 回退路径缺失——启动覆盖唯一根因
**分歧**：上游改正未就绪期输出 type5×60→type2×5→type1——我方仅在 FIX/FLOAT 时输出——启动 ~24-44 历元无输出
**行级翻案**（12-27）：upstream 同样整体剔除无改正星（`mrtk_clas_osr.c:1450`）——差在**少星浮点解输出门语义**——upstream udion ns=17 全程
**影响**：missing-epochs 判据边缘 FAIL（44 vs 阈值 36）+全程 RMS 启动瞬态——**实施队列首位**
**EPHTIME 平反**（实验实证）：启动延迟非星历门——纯输出路径缺失

### 🔴 A4. 157U 首 fix +84 vs upstream +40——保守方向偏差
**机理**：统一 60s 成熟门对 157U 过度保守（该数据集改正轮换完成更早）
**影响**：TTFF 166s——但覆盖/精度仍胜 upstream——纯点火时序偏差——例外登记

### 🟡 A5. STRICTFEED 周期性缺口（mod30 相位 1-3/11-13/21-23 各 3s）
**定性**（12-26 终审）：**非忠实 artifact**——upstream realtime 参考 3598/3598 零缺口——我方 strict 缺口系混合代容忍差——upstream 重对齐链在部分解码窗内回退一致旧代而我方失败
**候选**：TROP_SHIFT vintage hack 移除后覆盖倍增（1547→3204）但残余——开放调查（非测试复现必需）
**关键悬念**：vintage 机理——hack 系 157U 必需但伤 239Q——upstream 解码完成延迟真机制未解

---

## 二、代码级简化登记（逐条 file:line）

### 🟡 结构简化（行为有影响潜能）
| # | 位置 | 简化内容 | 影响评估 |
|---|---|---|---|
| S1 | `mrtk-io/src/sig.rs:94` | code2ix/sigplan 信号偏好静态简化 | 现役数据集信号组成固定——新接收机类型需重估 |
| S2 | `mrtk-models/src/antenna.rs:30` | freq_num2ant_idx 静态默认映射 | 现役单天线配置——无实害 |
| S3 | `mrtk-rcv/src/ss2.rs:61` | UTC 参数表未读 | 定位链无消费——零影响 |
| S4 | `mrtk-rcv/src/novatel.rs:279` | GLONASS FDMA 信道槽位简化 | GLONASS 未激活——零影响 |
| S5 | `mrtk-nav/src/eph.rs:91` | satno() 系统频带固定范围 | 扩展星座需重估 |
| S6 | `mrtk-rtcm/src/msm.rs:440` | adjday_glot 日滚动简化 | RTCM 转换链未激活 |
| S7 | `mrtk-clas/src/ssr.rs:14` | t0 (time,sec) 对→gpst 秒 | 语义等价——⚪ 无害 |
| S8 | `mrtk-clas/src/decode.rs:207` | anchor_week_ref 单通道启动简化 | 157U 双信道场景需重估——**st12/2ch 相关** |
| S9 | `mrtk-clas/src/bank.rs:854` | bank carry 层保持零 | 改正间断连续性——与 A5 或相关——待评 |
| S10 | `mrtk-ppprtk/src/resamb.rs:152` | L2C 码鉴别不可分（m=5 恒 false） | 上游亦罕用——低危 |
| S11 | `mrtk-ppprtk/src/resamb.rs:230` | 表外范围 1.5 底简化 | 边界工况未触 |
| S12 | `mrtk-models/src/geoid.rs` | GSI grid 未移植（上游默认一致） | ⚪ 对齐非分歧 |
| S13 | `mrtk-clas/src/bank.rs` TROP_SHIFT=-45 vintage | **非上游行为的仿真 hack**——157U 必需但伤 239Q——检索链中达上一代 | 🔴 **机理未解的现役仿真层**——upstream 解码完成延迟真机制开放调查 |

### ⚪ 已验证无害/对齐项（结案）
comp E5a 跳过·Galileo seleph I/NAV·stec0/stec 双轨·bias delta+base 合成空转——全部结案在案

---

## 三、战役结案项索引（12-21→12-27 全路径）

### ✅ 终端修复链（按时间序）
1. **claslib 语义布局**（12-25 终刀）——QZSS L2 恢复——157U 垂直 +0.300→-0.030
2. **QF 行索引错位**（12-24）——水平车道矫正——E 偏移消除
3. **天线真因**（12-24）——TRM59800.80 vs TRM55971——垂直漂移治愈
4. **PAR chi 门构造性坏死移除+rotation 翻案回退**（12-24）
5. **FEED_DELAY 根因治愈**（12-26）——l6/obs 窗口非对齐数据集索引喂流缺陷——st12 float→97.8% fixed
6. **QZSL5 实验否决**（12-26）——信号配对非 022Q 残余根因——E 偏移配置穿越性
7. **EPHTIME 平反**（12-27）——启动覆盖唯一根因=A3 输出路径

### ✅ 翻案记录（探针纪律教训）
电离层"冻结"系 off-by-one 假象·upstream $SAT resp/resc 列语义颠倒——**探针索引基准须先验证**

---

## 四、mrtk-rs 结构设计评估（12-27 新增维度）

### D1. crate 架构对照——粒度合理但分布失衡
| crate | 行数 | upstream 对照 | 评估 |
|---|---|---|---|
| mrtk-clas | 6435 | clas 5 文件 ~7.9k | ✅ 深度对等——bank/corrmeas/interp 链完整 |
| mrtk-ppprtk | 4000 | ppp_rtk.c 3.5k | ✅ 对等——但 engine.rs 1689 行单文件集中度过高 |
| mrtk-rcv | 5268 | data 散布 | ✅ binex 直通落地——格式覆盖齐 |
| mrtk-opt | 4216 | mrtk_opt/options | ✅ conf 系统完整——toml/legacy 双轨 |
| mrtk-rtcm | 3223 | rtcm 族 | 🟡 骨架-中段——转换链未激活验证 |
| mrtk-rtk | 2243 | rtkpos.c 3k | 🟡 主干在——legacy RTK 车道细节差距 |
| mrtk-nav/models/io | 9348 | models+data | ✅ 模型层完整 |
| mrtk-rtksvr | 1107 | rtksvr.c 1.8k | 🟡 骨架——生命周期在但实时闭环未验证 |
| mrtk-stream | 992 | stream.c 3.9k+svr 0.8k | 🔴 浅——ntrip/serial 骨架 |
| mrtk-post | 908 | postpos.c 2.9k | 🔴 骨架——**post 正典路径缺口**（A0） |
| mrtk-cli | 187 | mrtk 统一二进制 | 🔴 骨架——无子命令体系 |
| **空白** | 0 | **madoca 2.7k+has+b2b+vrs 2.6k** | 🔴 **整体空白** |

### D2. 架构性技术债务（按严重度）

**🔴 D2-1. 实验 harness 单体化——ppprtk_full.rs 2359 行+237 env 门**
- 事实：env::var 门全仓 **237 个**——其中 **123 个在生产 crate src 内**（mrtk-clas 8 文件/ppprtk 5 文件等）——examples 独占 114 个
- 构成：①现役配置门（EPHTIME/FEED_DELAY/CORRMAT_T——退役后应为 config 字段）②**死实验残留**（SEED_WRONG/FLIP_IONO/GALE5AINV/CHI_OFF/FREEZE_POS/HOLD_ALWAYS/CODE_ONLY/AR_L1ONLY/LATEST_BIAS/BIAS_SHIFT/FEEDALL/GALF1_OFF 等 16+ 实锤）③一次性探针（~200 个 DEBUG 门）
- 危害：行为面组合爆炸——正确性依赖隐式 env 状态——复现不可审计——**战役取证价值已收割**
- 处置建议：①现役门转 harness config struct（显式参数化）②死实验门全删（git 历史保留）③探针门统一 feature-gate 或剥离——**卫生战役预估为独立工作项**

**🔴 D2-2. vintage hack（TROP_SHIFT=-45）系默认路径内的非上游仿真层**
- 157U 必需（无则 2.08m）但伤 239Q（0.211 vs 0.092）——**机理未解却承载正确性**
- 结构上系 upstream 解码完成延迟的错误层仿真——真机制开放调查——治本前系最大单点正确性风险

**🟡 D2-3. 引擎输出门语义——SOLQ_FIX/FLOAT 才输出**
- upstream 输出门更宽（少星浮点/SPP 降级解）——A3 根因
- 设计启示：输出层应与求解质量分层解耦——upstream sol.stat 多级语义

**🟡 D2-4. 测试方法学双层结构**
- utest 层：golden 测试内嵌上游期望值——逐位/机器精度对齐——**优点：回归保护强**
- 集成层：example harness 实数据驱动——非 cargo test——pos 文件落 /tmp——**脆弱**（/tmp 易失/竞态/无 CI）
- 正典化方向：mrtk-post crate 补全后集成测试走 cargo test+持久资产路径

**⚪ D2-5. fidelity 注释传统——设计优点**
- 全仓" fidelity: upstream 行号"注释体系——对照审计可溯——**保持**

### D3. 引擎结构评估
- engine.rs 1689 行/67 pub 项/3 顶层 fn——**接口宽而实现集中**——DD 形成/AR/滤波/输出耦合
- upstream 对照：ppp_rtk.c 3.5k 行同样单体——**结构同构非债**——Rust 重构机会（滤波器/AR/状态分离）系可选非必须
- sigplan/obsdef 语义布局架构（12-25 战役产出）——**设计正确性已验证**——上游同构实证

---

## 五、未覆盖部分全量盘点（更新版）

### U 类——子系统空白/骨架
| # | 子系统 | upstream 规模 | 我方状态 | 测试面影响 |
|---|---|---|---|---|
| U1 | rtksvr/stream/trace 实时基础设施 | ~6.5k 行 | 🟡 骨架（rtksvr 1.1k+stream 1k） | **~100 测试**（rtksvr 生命周期/stream/rcvcmd/trace_sink/实时集成） |
| U2 | MADOCA 整体 | 2.7k 行 | ❌ 空白 | 26 测试 |
| U3 | VRS 模式（cssr2osr 第二路径） | 2.6k 行 | ❌ 空白 | 38+11 测试——**数据集已备**（ref_VRS/ST12_VRS/L1CL5_VRS） |
| U4 | HAS（Galileo E6-B） | 3 文件 | ❌ 空白 | 11 测试 |
| U5 | BDS PPP-B2b | 1 文件 | ❌ 空白 | 5 测试 |
| U6 | mrtk 应用层子命令（post/run/relay/convert/cssr2rtcm3/l6extract/ssr2obs/ssr2osr/bias/dump） | apps 10 项 | ❌ cli 骨架 | 集成测试全部依赖 |
| U7 | PPP-AR 细节（mrtk_ppp_ar.c 1k）/pppiono 区域层 | 1.4k 行 | 🟡 部分（nav/pppiono） | IGS PPP-AR 36 测试主干已现——变体空白 |
| U8 | RTCM 编码/MSM 转换链 | rtcm 族 | 🟡 骨架在——未激活 | cssr2rtcm3/ssr2obs 11 测试 |
| U9 | PPC benchmark 套件 | scripts/benchmark | ❌ | **外部阻塞——授权数据集** |

### 测试面全景终审（448 ctest）
| 类别 | 数量 | 状态 |
|---|---|---|
| utest 移植层 | 33+49 | ✅ 全量/大部分——130 套件绿 |
| utest 基础设施族（trace/rtksvr/stream/rcvcmd） | ~32 | ❌ U1 依赖 |
| claslib PPP-RTK 主干+变体 | 44 | ✅ **主干四数据集判据过**——🟡 变体矩阵（sf/alpha/snrmask/30s/2ch 配置级）未逐项 |
| claslib VRS/ssr2obs | 49 | ❌ U3 |
| IGS PPP/PPP-AR | 36 | 🟡 主干复现——变体未逐项 |
| MADOCA/HAS/B2B | 42 | ❌ U2/U4/U5 |
| handover/实时集成 | ~79 | ❌ U1 |
| fuzz 回放 | 23 | 🟡 解码器在——回放 harness 未建 |

---

## 六、复现终审记分板（12-27 upstream 官方判据实测）

| 数据集/测试 | rel 判据 | abs 判据 | 状态 |
|---|---|---|---|
| 239Q claslib_ppp_rtk_bnx | skip-90 0.096 PASS（tol 0.10） | **4.58/7.37cm PASS**（tol 9cm） | ✅ 双 PASS |
| st12 claslib_ppp_rtk_st12 | skip-90 0.107 PASS（tol 0.15） | **4.57/8.67cm PASS**（tol 12cm） | ✅ 双 PASS |
| 022Q claslib_ppp_rtk_l1cl5 | skip-90 0.109 PASS（tol 0.12） | 1σ 7.59 PASS·95% 10.9 边缘 | 🟡 主判据 PASS |
| 157U claslib_ppp_rtk_2ch | skip-120 0.091 PASS·skip-90 0.106 边缘 | 1σ 9.42 PASS·95% 11.1 边缘 | 🟡 主判据 PASS |

**例外族终案登记**（全部证据链在案·无一未说明不一致）：
①启动瞬态+覆盖边缘——realtime 框架固有+A3——upstream realtime 自身启动段 1-3m×15 历元实证
②157U 启动保守 +84s——统一成熟门数据集间差异
③95% 尾部边缘——车道彩票家族残余——历次固定彩票终局敏感

---

## 七、优先级建议（复审产出）

**价值×成本排序**：
1. **A3 输出回退路径**——唯一剩余人造缺口——启动覆盖+瞬态双例外根治——机制行级锁定
2. **claslib 变体矩阵**（sf/alpha/snrmask/30s）——配置级低成本——每变体半会话级
3. **env 门卫生战役**——237→现役 config 化+死门删除——正确性可审计性——独立工作项
4. **vintage 机理终案**——最大单点正确性风险——upstream 解码完成延迟真机制
5. **VRS 子系统**——49 测试解锁——数据集已备——U 类最高价值
6. **rtksvr/stream 基础设施**——~100 测试解锁——工程量大
7. **MADOCA/HAS/B2B**——42 测试——独立子系统
8. **mrtk-post 正典化**——post 框架判据直通——A0 框架分歧根除

## 审阅方法论备注
- 行为门控全部有 ledger 取证链——但卫生战役未做前复现须显式 env 审计
- 探针纪律：索引基准/精度位数须先验证——off-by-one 假根因教训两立在案
- 例外三级制：语言特性/上游 bug/其他可推敲——全部附证据在案
- /tmp 易失纪律：数据资产 ~/.cache/mrtk-rs-data/——pos 产出即收


## 附录 G——env 门卫生战役工作清单（12-27 审计实测 240 门）

| 类别 | 数量 | 处置 |
|---|---|---|
| 现役配置门 | 18 | **转 harness config struct**——EPHTIME/FEED_DELAY/CORRMAT_T/TSTEP/SNRMIN/NF/IDXCAP/MAXEP/DATA_DIR/*_FILE/STRICTFEED/ATX_PATH/OTL_PATH/ISB_FILE/EPHWARM |
| debug/probe 探针门 | 105 | 保留但统一规约（feature-gate 或统一前缀）——战役取证价值持续 |
| **死实验门（实锤 34）** | 34 | **删除——12-27 wave1-6 已除 21**：SEED_WRONG/SEED_REF/FLIP_IONO/GALE5AINV/GALE5AZERO/CHI_OFF/FREEZE_POS/HOLD_ALWAYS/CODE_ONLY/AR_L1ONLY/LATEST_BIAS/BIAS_SHIFT/GALF1_OFF/KEEP_BROADCAST_FALLBACK/IONO_FREEZE/HOLDDXY/MIN_AR_T/GALDELAY/ERRIONO/ACCEL_H/ACCEL_V/ADPT/DYN/HOLDVAR/HOLD_RATIO/MINAMB/BASE_COMPOSE——**残余**：FLIP_ANT/FEEDALL/AR_T0/IONO_T/IONO_PRN/DISP_REJ/TROP_SHIFT/NO_VINTAGE⚠（probe 支撑/边界保留/机理在途） |
| NO_* ablation 门族 | ~40 | 战役故障隔离工具——取证价值已收割——评估删除/保留——**注意 NO_VINTAGE/TROP_SHIFT 系 vintage 机理调查在途物——缓删** |
| PPP_* 族 | 若干 | PPP 战役残留——同评 |

**战役纪律**：NO_VINTAGE/TROP_SHIFT 例外——vintage 机理终案前保留——其余死门删除系机械性低风险大批量工作票
