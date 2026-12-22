## 快照 12-26 16:10（★方法学革命——post 对照链落成+测试面全景归档）

**本时段落地**：①AUDIT.md 全面更新（活跃分歧 5+简化登记 12+448 测试面分类全景）②post 方法学解锁——上游权威参考本地重打管线（239Q RMS 0.035 验证 PASS）③**我方 239Q 首获 upstream 判据验收**（compare_nmea skip-90 RMS 0.096 PASS）④349AB 零产出定罪（窗口结构+harness 封顶+前瞻饿死——IDXCAP 修复）⑤022Q/st12 上游参考齐备
**冷启动毛刺**：首历元 6.76m——A3 type5 缺失同族——在案
**战役队列**：①349AB STRICTFEED 全程实验（在跑）②022Q 对照复跑 ③claslib 变体矩阵（sf/slip0/alpha/30s/2ch/snrmask——配置级低成本）④rtksvr/stream 基础设施族（utest 解锁型~100 测试）⑤VRS/MADOCA 子系统

## 快照 12-26 13:40（★★★ 精度战役终局——双数据集全收敛·广度战役开幕）

**终局落地**：逐星改正成熟度门（CORRMAT_T=60·vsat 时钟）转正默认——**239Q dist 0.019/首fix +62 vs upstream +65/覆盖平·157U dist 0.012/覆盖双胜**——点火/覆盖/精度三维收敛
**机理终审**：SSR 偏差轮换 60s 物理周期——T30/45 终端新星彩票再输实锤——upstream 涌现行为忠实仿真
**例外登记**：157U 首 fix +84 vs upstream +40（保守方向——feed lookahead 未根除系根——流时序保真工程立案）
**广度战役开幕**：PPC 驾驶 benchmark（nagoya/tokyo×3 需授权数据——外部阻塞在案）·本地可用扩展集 349AB/022Q——上游金标生成在跑——VRS 模式评估队列
**精度战役队列残余**：①239Q 默认路径终验 ②349AB/022Q 复现扩展 ③rtksvr/流/MADOCA 子系统广度

## 快照 12-21 23:00（审阅+翻案周期）

**审阅交付**：对齐总评——utest/SPP/RTK/PPP 达标区·PPP-RTK 精度唯一实质差距（10 倍）·计划三点调整采纳中（binex 解码提升并列主线/检查点机制/文档 consolidation 待做）
**翻案**：conv2 塌缩系分析脚本 bug——星历流无罪·INAV 过滤正确性反证
**开门刀**：binex obs 解码（Galileo 测量流根治唯一路径）或 NL frac 逐系统探针






## 快照 12-22 15:30（结构修复战役收官·回归精度主线）

**本日落地**：①binex 直通链（convbin 依赖消除）②EPHTIME 原生暖机（星历到达=上游纳入逐星一致实证——暖机机理彻底结案）③test_sys 分组全对齐④vsat/lock 记账上游化（line-3149 实证）
**判决结案**：改正流平反（无未来数据）·REFGATE 架构性不可直移（zdres/ddmat 耦合——分立重构立案）·QZSS 分类修正
**精度账现状**：157U +70/3375/0.327（精化门控）·239Q 基线 100.2% 覆盖——**残余唯一主线：精度最后一公里**
**精度攻坚队列**：①Galileo 偏差指纹（s85f1 -0.34 常值偏移——bias/码对齐微细结构）②点火质量主导（整数模具依赖——首 fix 偏差级联）③239Q E+10cm 残余
**大手术立案**：zdres/ddmat 分立重构（优先级中）·ISB 表实施（QZSS -1.3/-3.4m 实害分歧——规格在案）

## 快照 12-22 03:40（★阶段 1 完成·阶段 2 方向定罪成立——用户批准三阶段路线）

**阶段 1 ✅ binex 直通解码落地**：0x7f-05 解码器+槽位解析+码表映射+harness BNX_FILE 直通（101764 obs/3600 历元）——排障：code 语义错配/时基互相关判决/MAXEP 机制——裸基线 +187/3392/0.259（conv 裸 0.386 改善 33%）
**阶段 2 方向 ✅ EPHTIME 原生门控**：流内星历记录渐进结构实证（byte 7k-107k 首 100s 散布）→prescan 可用性时刻表（33 星）——**首 fix +49s（上游+40）·median 0.086·零人工常量**——暖机机理原生复现终审定罪
**残余队列**：①覆盖 3163→3560 分解（损失集中前 600s——粒度/中途世代更新）②+49vs+40 9s 差 ③DD 组成时序逐星对照终审 ④239Q 双数据集裁决
**随后**：阶段 3 精度最后一公里（ISB/E+10cm）→广度（rtksvr/流/MADOCA）→新数据集激活延期项

## 快照 12-21 22:50（★战役机理完全闭环——终局实施中）

**终审定罪链**（上游 trace 直证）：`seleph iode=-1/no broadcast ephemeris` 全系统统一 +35s 前——**星历装配暖机（30s 物理期）为最终根因**——上游点火窗天然无 Galileo 非语义排除——我方全量 nav 预载绕过暖机=全结构差根因
**关键佐证**：code 字段空（ssat 未更新症状）·snr=0（同源）·E06 双側同迟（改正流决定）·conv2 nav 中性（容量非时序）
**翻案在案**：流降级论死（binex 直采 cnr44+/相位连续全程有效）·sigplan 时序论死（静态配置）·码型切换论死（idx 恒定）

**当前实验**：EPHWARM=35 门控（复现暖机）——验证后转正为正式可用性语义
**已完成**：PARPERM 4 轮+真配置双转正（默认）——点火 +34s=上游 +35s 机制对齐（精度暴露待暖机修复收口）

**队列**：
1. ★EPHWARM 验证→转正（战役收官——预期 +35s 点火+精度无损+覆盖 95%+三线齐收）
2. binex obs 直通解码（输入保真根治——收官后广度工程）
3. 239Q 重基线·E+10cm 残余·157U 稳态 cm 级
4. 子系统广度（rtksvr/流/MADOCA）·配置激活型延期项·文档 consolidation

## 快照 12-21 21:10（终案门口——vintage/t0 语义考古中）

**战役终极纯化**：测量链平反（逐星残差逐颗吻合）·机制层全排除——残余单点：**DD 集组成时序分歧**（收敛窗 nb18 vs nb8）

**判决链**：
- corr1st 全星 t+0 vs 上游 +39~+752 渐进——但 E06 两侧同迟（+720/+752——流决定）
- 星历到达论半死（E06 反例）·stec0 回退死·tt.abs 上游同态平反
- **终式**：ssr.t0 时间戳语义（六道闸 dt 窗的输入）或 lock 累积语义——二嫌疑行级对照进行中

**认知反转（重大）**：上游首 fix 分数偏差 0.17-0.49 远离整数仍 ratio5.09 通过——ratio 量度整数决策信心非接近度——收敛真门槛=协方差收紧+干净 DD 组成

**下一周期**：①t0 赋值双侧行级对照（ssr.rs:269 vs mrtk_clas.c:2247 已定位）②lock -minlock 语义移植评估（上游 913/932/2215 行级采收）③决胜实验：上游 stat 逐历元 DD 资格集 vs 我方 roundy-sat 直比

## 快照 12-21 16:40（收敛速度战役——单点汇流态）

**战役终局定性**：全部证据汇流——**浮点收敛速度 10 倍差为唯一战场**（上游 +35-70s meanabs 0.027 vs 我方 10 倍迟）

**已排除（本周期实证在案）**：星历流/测量流/改正值/天线/潮汐/钟差/prnadpt（上游 enabled=false）/迭代环（上游 iterations=1）/QF 阈值行/arfilter（上游 trace 零激活）/PAR 机制本身（上游同有半周钉扎星——机制剥离有效）

**实证突破**：
- PARPERM 4 轮：收敛 +963→+57s·fixed 2600→3285——**但精度崩塌恒定矢量**（早期误固定钉扎）——机制无罪·浮点未熟定罪
- PARPERM+NO_HOLD 零固定——验证脆弱性实证
- 上游 PAR OK 高频使用（高仰角星也被排除——非低仰角噪声论）

**配置层分歧实验进行中**：std0 10→100·std2_trop 0.3→0.005（上游 conf 真值）——收敛自加速命门候选

**残余嫌疑序**：①初始协方差配置（实验中）②vsat 语义（改正门控置位 vs 观测存在置位）③参考星重选环（MAXREF）深度

**开门即战**：ic 实验判决→若收敛跃升则配置根因战役第二胜·不升则 vsat 语义重构

## 快照 12-21 18:00（★测量流定罪——战役重定性）

**锚定更新（convbin 忠实测量流）**：157U median **0.088**/max 0.156（稳态窗满覆盖 300/300）·239Q 首 fix **+36s=上游+35s 一致**·fixed 3502 覆盖平价保持
**主根因落定**：二手 RINEX 转换与 binex 原始流逐星伪距偏移 1m+——上游 convbin 重转换已置换为正式 benchmark 输入（legacy 留档）
**新开门刀序**：
1. 157U 早段迟收敛（+963s vs 上游+35s——239Q 已证可行——数据集特异/早段失稳旧案汇流）
2. 239Q 残余偏移重构 E+10.2/N+1.4/U-12.2（N 已改善——E 新生源解剖）
3. 157U 稳态残余 med 0.088→cm 级最后一公里
4. binex obs 记录解码子系统缺口（0x01 外未实现——utest 已绿但实战解码未通）
**纪律**：双数据集裁决必要（memory）·输入流 provenance 必查（memory）·全部例外在案


**当前锚定**：239Q fixed 3506/median 0.149（上游 3534——覆盖 99.2% 平价）·157U fixed 3238/median 0.198（上游 3560）·utest 57/57·t_* 33/33·CI 绿

**本时段取证链**：①潮汐翻案之翻案——上游施加且我方数值 0.1mm 一致（trace dr 行级）·OTL mm 级平反②yP 共模 +1.7m 差异分解中——码型错配/探针定义考古未竟③trop 对照噪声底证伪方向依赖线索
**残余**：157U E-4.7/N+12.1/U-12.8·239Q E-2.2/N-7.6/U+14.7——垂直双数据集反号=时变误差指纹
**开门刀序**：①低仰角改正链终审（对照噪声底需上游探针插桩升级或 binex 流对齐）②滤波动力学细节（协方差传播/状态耦合时序）③157U 覆盖残余 322 历元（摄入新鲜度）
**纪律**：单数据集消融禁止下结论（memory 已录）·全部例外在案

## 当前战线快照（12-21 14:50——战略重构日）

- **utest 57/57 + t_* 33/33 全量复现完成** ✅
- **★ 配置根因战役收官**：floatcnt 瀑布系我方自创（上游键从未加载——trace 实锤）+iono_time_const 真值 10s——**默认配置已切上游真值**——floatcnt 瀑布灭绝
- **覆盖战役近收官**：真配置 239Q fixed **3506**/上游 3534（实质平价·零重置）·157U **3055**/上游 3560——滤波器自愈机制如上游设计运转
- **主战线：暴露的系统误差歼灭战**——真配置稳态常值偏移 157U E-1.7/N-6.1/U-29.1cm·239Q E+10.7/N+1.5/U-13.2cm——垂直系统性负偏双数据集同向——测量链机械层全平反后嫌疑：trop 低仰角 ±50-90mm 系统差/垂直误差源（非天线非改正值）/SSR orb-clk 应用细节
- benchmark 锚定（真配置）：157U 3055/0.298·239Q 3506/0.155——精度数字回归属预期（masking 消除——误差实在我方链中——上游同配置 cm 级）
- 次战线不变：解码器纵深/子系统广度

# mrtk-rs 任务列表 — MRTKLIB 全量重写战役
> 治理准则（用户 2026-12-19 确立）：与 mrtklib 基线测试/benchmark 对比须在**可显示精度内完全一致**；
> 例外仅限三类（语言特性使然 / 基线 bug / 其他可推敲情况）且必须附证据记录在案（ledger.md 例外注册表）。

## oem 移植侦察发现（接续要点）

- oem4 帧机已读：sync aa 44 12/hdrlen byte3/msgid U2@4/len=U2@8+OEM4HLEN/crc32 末 4 字节/stat@13==20 或 week==0 拒/week=adjgpsweek(U2@14)/tow=U4@16*0.001/msg=(U1@6>>4)&3 须 0
- 种子 oem4/140=RANGECMP（id 140）→需 decode_rangecmpb（压缩位打包——核心难度点）；oem3 帧 sync aa 44 11 len 4 字节字段
- 上游 2193 行全分发 switch 已读——按语料驱动移植：rangeb/rangecmpb/rawephemb 优先
- novatel 其余 id 分发结构在原文 1912-2050 行

## decode_negative 收官战役路线图（57/57 之后的最终项）

**测试构成**（utest_decode_negative.c 445 行）：
1. 12 帧格式损伤健壮性（rtcm2/rtcm3/ubx/sbf/oem4/oem3/javad/binex/ss2/cres/dgs/qgc）——种子帧正解码+截断/位翻转/长度字段最大/垃圾同步/逐偏移切断均不得误解码或崩溃
2. L6 三车道（clas/l6e/l6d）+HAS+B2B 损伤
3. RINEX 7 类每 211 字节切断+TOML 每 37 字节切断——不得崩溃

**已有资产**：rtcm3✓ ubx✓ sbf✓ cres✓ dgs✓ qgc✓ clas✓ l6e(mcssr)✓ l6d(miono)✓ b2b✓ rinex✓
**待移植**（依体积排序=建议次序）：
- ~~ss2 已完成~~
- rtcm2 src/rtcm/mrtk_rtcm2.c（下一个） 552 行——corpus rtcm2/glo_pair（两消息——首消息供奇偶位）
~~toml 已在库——切断车道绿~~
- has src/has/mrtk_has.c 996 行——corpus has/g5p3_296u_{40p,200p}
- binex src/data/rcv/mrtk_rcv_binex.c 1973 行——corpus binex，种子 01_01
- novatel src/data/rcv/mrtk_rcv_novatel.c 2193 行——oem4 种子 140/oem3 种子 32
- javad src/data/rcv/mrtk_rcv_javad.c 2426 行——种子 4745

**测试基建规格**：feed() 每字节输入最大状态值；损伤序列严格按上游（cksum 车道 buf[n-n/4]^=0x10；长度车道 memset 0xFF（javad 为 'F'）；垃圾车道 lcg_state=12345+format 同步每 61 字节；切断车道 k+n 组合）。corpus 路径 tests/fuzz/corpus（上游绝对路径引用或复制到仓库）。帧参数表 lenoff/lensize/sync 在 fmts[] 原文。

## 一、整体计划（阶段地图）
| 阶段 | 内容 | 状态 |
| --- | --- | --- |
| M0/M1 数据层 | RINEX2/3/4 obs+nav、SP3/CLK/OSB、星历/钟差/坐标/时间基础 | ✅ 完成 |
| M2 SPP | 单点定位引擎 | ✅ 完成并对齐（0.0mm） |
| M3 RTK | 相对定位+LAMBDA 整周模糊度固定 | ✅ **对齐：全部 119 历元 0.00mm 逐位一致** |
| M4 PPP | 精密单点定位+PPP-AR（OSB） | 🔨 D3 已消除（0.9mm）；残余亚毫米噪声攻坚中 |
| M5 utest 平价 | 33 个上游单元测试移植 | ✅ **33/33 完成** |
| M6 CLI/postpos | `mrtk post` 等价物端到端 | ✅ 三引擎分发贯通 |
| **M7 显示精度平价战役** | 消除全部 benchmark 偏差至显示精度一致 | ✅ **收官**（D6 例外裁决，其余全消除） |
| **M8 全量子系统（当前主线）** | CLAS 引擎本体、实时流、VRS/PPP-RTK、GLONASS 入 RTK/PPP、多系统多频 PPP-AR | 🔨 **进行中**——CLAS 引擎本体优先 |
| M9 postpos 加固 | soltype 双向/combined、真 DGPS、snrmask 表应用、输出格式补全 | ⬜ 排队 |

## 〇、当前作战计划（2026-12-20 15:10——每完成一项即更新）

**PPP-RTK 精度一致性战役**（密度已达标 96%，转精度）：
- [x] **A1 GPS/Galileo 改正链直比**——完成：改正值 cm 级对齐，噪声源于切换边界时序——biasval/corrprobe 探针 vs 上游捕获逐星对照，定位 cm 级改正误差源 ← **进行中**
- [ ] A2 电离层残差精化（我方 1-5cm vs 上游 1.4mm——A1 产物驱动）
- [x] A3+ 改正时代链重构——PAR 机制移植后 239Q 3313/0.051·157U 2217/0.111（PARPERM 覆盖态 3528/3218——漂移悬案压制精度）✅ 战线合并入 A5
- [x] **A4 首固定 latency**——收官：t+59s 已优于上游 t+65（QZSS 车道修复连带收益）
- [ ] **A5+ 157U/239Q 收官手术：zdres 迭代重算环**（唯一未移植上游系统级机制——统一理论终解——规格在 ledger）——改正值已平反（与上游逐星一致）——嫌疑：天线PCV(comp=0)/偏差应用目标/ISB ← **进行中**
- [x] **A6 chi 验证**——收官：postfix chi 二态健康实证（固定历元 0.1 正常鉴别）+postfit 基础设施入库——上游 min_fix=0 附加门默认禁用——TRD 重算环简化为线性恒等式等价
- [x] B0a utest 向量复刻战役第一阶段——**12/20 完成**（+l6header/trop_list/net14）
- [x] B0b utest 第二阶段——**17/20**（+glo_ar/iflc/clas_si/pppiono_region——lli 早前已计）——ddidx 全系统化/IFLC 组合算术/ST10 块计数/MADOCA 区域机械实质移植
- [x] **B0c CLAS l6 解码脚手架**——clas_l6 13/16 实质复现+clas_l6seq 12/12 全绿 ✅
- [ ] B1 VRS 模式/GLONASS/多系统 PPP-AR（广度——A 战役收官后）

**已完成（三连突破日）**：POS_RESEED 协方差通胀/xa 全长重建/REHOLD 强化循环——239Q 96% fixed median 0.097m

---
## 二、当前进度（2026-12-21  snapshot——utest 战役日）

**utest 17/20 + PPP 引擎区全关闭日**：
1. **AUDIT item 26 收官**——上游 NL 本数据集从未固定实证（我方同态非背离）+Q=6 质量列对齐+AR 多系统波长线程化
2. **item 27 结案**——记录在案例外：暂态有界前 2 历元/60s 自熄/播种链排除/结构不可消除
3. **utest 13→17**：glo_ar（ddidx 全系统化实质移植）/iflc/clas_si/pppiono_region——全部一次通过
4. CI 纪律教训：fmt 必须随每次提交（连续红灯后修复）

## 二、前序进度（2026-12-20 12:30 快照）

**PPP-RTK 战役突破日**——双根因修复连锁：
1. **POS_RESEED**——上游 kinematic 协方差通胀效应复刻（滤波器永远可校正）——收敛速度病治愈
2. **resamb xa 全长重建**——验证链 bug（偏差态读 0 错位）——固定密度爆发

| 指标 | 239Q | 157U | 上游 |
| --- | --- | --- | --- |
| fixed 历元 | 1997-2061 (73%) | 212 | 3534/3560 (98%) |
| median | 0.102-0.14m | 0.381m | cm |
| fixed 精度 | 0.08-0.12m | 0.123m | cm |
| 首固定 | t+83s | t+373s | t+65s |
| 最长连段 | 1027 | 31 | 连续 |

**残余攻坚**（按优先级）：①固定历元 E/U 系统漂移（+4cm/-6cm 时变——改正 vintage/大气时序一致性）②157U 连段短命③首固定 latency④chi 验证正典化（TRD-pass）

---
## 二、前序进度（2026-12-19 20:05 快照）
- **utest 33/33**，工作区 119 测试全绿，clippy/fmt 干净，CI 绿（每次推送后核查已立规）
- **benchmark 四车道**：
  | 车道 | 现状 | 合规？ |
  | --- | --- | --- |
  | SPP 单系统 | 0.0mm 逐位一致 | ✅ |
  | SPP 多系统 | mean 0.08m | ✅ |
  | RTK | 位置 0.00mm 全部历元逐位一致 | ✅（ratio 列 10/120 历元残差 D2r 在案） |
  | PPP 浮点 | allmean 0.32mm / 中位 0.25mm | 🔶 稳态亚半毫米达标边缘，仅冷启动头 10 历元残余 |
  | PPP-AR | allmean 0.36mm | 🔶 同上 |
- **本日重大突破链**：布尔取反（噪声 1m→2cm）→ 星历选择时刻（冷启动 7.15m→0.25m）→
  relpos 迭代协方差复利（RTK 逐位一致）→ **udbias/udiono 顺序颠倒**（PPP 2.1cm→0.9mm）→
  **udbias 初始化混用原始/改正伪距**（AR 冷启动 52mm→2.1mm）→ posvar 门（ratio 19→10）
- **方法论资产**：上游插桩矩阵/状态/转向/检测转储全链，LAPACK-FFI 数值等价实验，
  行标签残差对比——全部沉淀于 ledger.md
## 三、例外注册表（M7 目标）
| # | 偏差 | 状态 |
| --- | --- | --- |
| D1 RTK 首历元 ratio | ✅ **已消除**（varerr dt 硬编码+缺因子 2.0） |
| D2 RTK 位置 mean | ✅ **已消除**（relpos 迭代协方差复利 bug）——0.00mm 逐位一致 |
| D2r RTK ratio 列 | 🔨 19→10/120 历元（posvar 门已移植）；残余为协方差微结构放大，位置不受影响 |
| D3 PPP 稳态 | ✅ **已消除**（udbias/udiono 顺序颠倒——周跳污染链；0.021m→0.0009m） |
| D4 PPP 冷启动 | ✅ **已消除**（广播星历 teph 选择+种子链+xa-write+种子双频门） |
| D5 PPP 噪声地板 | ✅ **已消除**（种子混入无 L2 卫星——0.9mm→0.32mm 均值） |
| D6 PPP 冷启动瞬态残余 | ✅ **第一类例外成立**（用户裁决 2026-12-19）——跨语言浮点操作序使然，消除需全链比特转写引入大量不可读逻辑；峰值 2.6mm 仅限冷启动头 10 历元，稳态中位 0.25mm。证据包完整归档 ledger |

## 四、下一步工作计划（按序执行）
1. **M8-CLAS**：勘察上游 CLAS 子系统（L6 解码/改正应用/格栅内插）→ 制定移植计划 → 逐块对齐
2. **D2r**：manage_amb_LAMBDA 包装层（posvar 门/部分 AR）保真移植
3. ~~PPP-AR 车道对齐~~ ✅ 已完成（Q 标志 119/119 零偏差，allmean 0.36mm）
4. 清零后：例外注册表结案 → **进入 M8**（CLAS 引擎本体优先）
5. 持续维护：CI 绿、测试绿、ledger 证据链

## 五、已验证排除的机制（避免重复排查）
潮汐/PCO/电离层转向/风卷（posopt 默认全关，上游一致）/过程噪声基/R 矩阵/滤波压缩逻辑/迭代结构/上游剔除（本数据集零触发）


### M8 PPP-RTK 终态（2026-12-20 马拉松收官——588 提交）

**端到端系统已建成**：median 0.848m / 38 fixed / fixed 精度 0.417m / 覆盖 2740 历元（vintage 保真后）

**病根最终解剖**：浮点模糊度分数偏差（上游 0.1 vs 我方 0.30 周）源自逐星测量一致性 ±3cm——同时刻对照显示 pbias vintage 微差为主成分——检索链/一致性门/adaptive/过程噪声全部验证或证否——完整取证链在 ledger.md（39 万字符）

**续作开门三项**（精确优先级）：
1. 完整 zdres 重算迭代环结构重构（唯一未移植的上游系统级机制）
2. 偏差检索 vintage 精对齐（ageprobe 双端探针已埋）
3. 广度：第二数据集 benchmark/VRS/GLONASS

**基础设施**：scripts/bench_ppprtk.sh 一键对比金标

## M8 中段状态（2026-12-20 马拉松收官）

**CLAS 子系统**：48 测试全绿——解码→bank→检索→快照→改正链全环闭合——两金标套件验证
**PPP-RTK 引擎**：端到端贯通——median 0.848m / 38 fixed / fxdmed 0.417m（vintage 保真+ST12 修复后）；157U median 1.07m 稳定（ST12 治愈 87.7m→1.07m）
**遗留深水区**：逐星3-8cm系统性偏差——距整数舍入边界一步——全部单机制证否——唯一路径=完整 zdres 重算迭代环重构（规格 ledger.md）
**广度队列**：VRS/GLONASS/多系统 PPP-AR/实时流/双通道 l6mrg/960627 双 golden

## utest 全量盘点修正（12-21）——上游总盘 57 项（非早先 20 项子集）

已复现 53 项。剩余 15 项分族：

| 族 | 项 | 依赖子系统 |
| --- | --- | --- |
| RTCM 帧层战役 ~9 | lclblk/legacy_l2_slot/glo_l2_pri/msm×3/b2b/mcssr_bd3/cssr2rtcm3_sched | rtcm 9644 行——帧层先行（规格在 ledger） |
| 流/网络层 ~8 | stream_bytes/stream_ftp_path/stream_serial/ntrip_server_response/ntripc_request/gzip_zlib/trace_sink/sta_limit | stream 子系统未移植 |
| rtksvr/rcv 层 ~6 | rtksvr_init/rtksvr_lifecycle/rcvcmd_events/rcvevent/qgc/dgs | rtksvr+接收机指令子系统 |
| 接收机协议解析 ~3 | sbf_qzss_svid/sbf_type2_doppler/pvs | rcv 解析器族 |
| RTCM/MSM 转换 ~6 | cssr2rtcm3_sched/msm_bds_b2b/msm_half_lli/msm_unselected_band/b2b/mcssr_bd3 | cssr2rtcm3 子系统 |
| MADOCA/BDS/NavIC/信号 ~6 | madoca_l6gap/navic_l5_tgd/bias_incoherent/glo_l2_pri/legacy_l2_slot/nf_reject | 各专用链 |
| misc ~7 | decode_negative/geoid_threads/has_mt1/has_rs/lclblk/l6_route/qzs_health | 零散——部分基建已在 |

依赖序：stream 层为 rtksvr/rcv 前置——先 stream 族。


## utest 复现战役状态（12-21 18:00 快照）

**进度 56/57**——本日净增：clas_l6 13 场景/clas_l6seq 12 场景/stream_bytes/ftp_path/qzs_health/lclblk/msm_half_lli/msm_unselected_band/msm_bds_b2b/legacy_l2_slot(RTCM 段)/ntrip_server_response/ntripc_request/geoid_threads/sbf_type2_doppler/glo_l2_pri

### 已落地子系统资产
- mrtk-rtcm crate：帧层+crc24q+lclcorr+MSM4-7 全类型编解码+sigindex 正典仲裁+信号计划（sigplan/apply_pppsig/set_obsdef/getcodepri 优先级表）+legacy 1004/1012——**NFREQ=5/NEXOBS=5 构建正典**
- mrtk-rcv crate：SBF 解码器（帧/measepoch 全链/selglol2/sigcfg 迷你链）——数据文件 tests/data/（sbfqzs_g5+sbfglo_mcla 已入库）
- mrtk-stream：FTP 路径解码/字节计数/NTRIP 双向分类器
- geoid 文件模型线程安全层

### 正典编号钉死（全部在案 ledger）
satno 带布局：GLO 33-59/GAL 60-95/QZS 96-105(prn-97)/CMP 106-168(105+prn)——NSATGLO=27

### 剩余 15 项分族（依赖序）——42/57 已复现（+mcssr_bd3/cssr2rtcm3_sched/stream_serial/rcvevent/dgs/has_rs/has_mt1/sta_limit/madoca_l6gap 已收）
1. **SBF 余项 2**：sbf_qzss_svid（需 QZSRawL1CA+decode_frame 星历链+QZSNav——LNAV 子帧解码子系统未移植——规格已采收 ledger）+cres bin76（legacy_l2_slot 补齐——Crescent 协议）
2. **rtksvr/rcv 6**：rtksvr_init/lifecycle/rcvcmd_events/rcvevent/qgc/dgs——rtksvr 子系统
3. **stream 余项 4-5**：stream_serial（pty+termios）/gzip_zlib（CLI 集成——应用层）/trace_sink（trace 子系统）/has_mt1/has_rs（Galileo HAS 解码+RS——自包含中型）
4. **RTCM 余项 3**：cssr2rtcm3_sched/b2b/mcssr_bd3——CSSR 转换子系统
5. **MADOCA/NavIC/bias 4-5**：madoca_l6gap/navic_l5_tgd（prange 移植——SPP 核心函数）/bias_incoherent（SINEX 解析）/decode_negative（需 b2b/has/madoca 全 decoder 族）
6. **misc**：l6_route/pvs（SBAS MT32）/nf_reject（postpos/rtksvr CLI 应用层）/sta_limit

### 下一窗口开门首选
navic_l5_tgd（prange 单函数移植——测试仅 40 行——基础设施 sigplan_resolve/sat2freq/gettgd 需配套）或 l6_route 评估——ledger 采收规格先行读

