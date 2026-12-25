# TASKS — 当前快照（2026-12-23 终态重写——去重合并版）

## 战役终态总账（upstream 判据终审——全部测量可复跑，证据在 COVERAGE.md）

### 主干车道
| 车道 | 终态 |
|---|---|
| 239Q base（rinex+binex 双车道） | ✅ abs+rel 双 PASS——RMS **0.066304**·fixed 3515/3599·确定性逐位复现（final_master） |
| st12 | ✅ 双 PASS——abs 4.57/8.67cm（tol 12）·rel 0.107（tol 0.15） |
| 157U | ✅ 三赢 upstream（首 fix/覆盖/dist） |
| 022Q/157U 主判据 | ✅ PASS |
| **vrs RTK** | ✅ **upstream 级复现**——skip-90 RMS **0.048**·fix delta **-0.11%**·fixed **3575/3580（99.9%）**·TTFF epoch 1（upstream 5）——决胜四连：per-constellation 配对+逐星电离层状态移植+std[1]=0.01+resamb 返回语义定罪（NFREQ3_PLAN.md 记分板在案） |
| f9p | 🟡 水平 cm 决胜（95% 11-16cm）——垂直 +25cm 深水区在案 |

### 变体矩阵（claslib_ppp_rtk——6 项 PASS）
| 变体 | 终态 |
|---|---|
| 30s | ✅ PASS——116/120 fixed（gate ≥100） |
| alpha | ✅ **逐字 PASS**——nb 序列与 upstream 一致（14/16·thres 逐值符 QF[0]） |
| qzs_ar_off | ✅ **全四项逐字 PASS**——freq3 归零 |
| regularly | ✅ PASS——5 resets·3570 恢复 |
| snrmask | ✅ PASS——upstream 脚本原样 |
| vrs beta=10 | ✅ 双判据 PASS——RMS 0.051·fix delta -0.92%——Gauss-Markov 衰减 fidelity 对齐 |
| l1cl5 | 🟡 分层——skip-90 一致性 PASS 0.110·abs 1σ PASS 7.42cm·fix delta PASS——残余：全窗 0.181（收敛瞬态）·稳态 0.108（整形混沌族）·abs95 9.53 vs 9.0 |
| sf | 🔴 深水区——17.8m 垂直系统差·TCONST 假说终亡——独立机理 |
| bnx | 🟡 端到端通（3514/3599 fixed）——双链互差 0.182 vs upstream 1mm——**绕行否决实证：分歧在引擎/信号语义层非输入链**——binex 输入链深水区降级 |

## fidelity 小项结案（12-23 午）
- lock 计数双倍增量修复（upstream 单增量语义）——首固定 epoch3 vs upstream 5 残余系 posvar 门收敛差非计数语义——边际收益尽结案
- fix-and-hold upstream 默认启用——minfix=1 逐位守恒——fidelity 缺口闭合

## 深水区台账（按价值序）
1. **收敛瞬态跨引擎公共病**——最高价值：f9p TTFF 471 vs upstream 130·vrs 30min 渐近尾·l1cl5 全窗 RMS——共享层（动力学过程噪声/测量加权/初始化链）——9 状态动力学三件套手术规格全档于 NFREQ3_PLAN.md（ix 压缩+NR 运行时化+传播）
2. **sf 单频 17.8m**——独立机理未定罪
3. **f9p 垂直 +25cm**——六项平反后残余（tide/OTL/doy/ztd/Galileo/comp 均平反）
4. **l1cl5 稳态 0.108**——整形混沌族（常值偏移=模糊度整数差非测量错）
5. **binex SNR 0.25-step 之谜**——解码器逐位同构却产不同量化——convbin 转换层数据源疑链——已降级非关键路径

## 在案例外（证据链固化于 COVERAGE.md）
- **TCONST=100 偏离 upstream 10**——对照实证 decay=10 回归（0.172 vs 0.069）——我方 decay 实现差配在案
- fix-and-hold upstream minfix=1 vs 我方 30——upstream 早期固定正确反证收敛深度差距
- 全程 RMS 启动瞬态——realtime 框架固有——skip-90 为有效判据

## 收敛深度战役——已决胜（12-23 档补记——文档曾过时）
- **selsat merge-join 未排序系蛰伏巨虫**——卫星饥饿根治（3→6 GPS 星）——全部收敛症状的深层根因
- 9 状态动力学接线完成——posvar 剖面与 upstream 同型（收敛速度对齐实证）
- receiver antenna PCV 移植——vrs 垂直系统差主体治愈
- 逐星电离层状态移植（vrs 车道）——FRAC ±0.4-0.5→±0.1-0.24cy——浮点质量建筑级修复
- ppprtk 车道回归净（final_master 含全部修复——RMS 0.066304 实证）

## 队列（价值序——12-24 持续校正）
1. **rtksvr/stream 子系统**（55 个 upstream rtkrcv CTest——最大剩余面——P1 流式壳+P2 文件流同步/真实 server-thread 输入解码/SBF decoded-nav/SPP-writesol/conf-toml 流配置/SPP covariance-time 输出/CLAS 改正到达+snapshot/update_global+grid selection/current-backup+PPPRTK corrected-measurement/epoch wiring+tidecorr/grid-OTL+SIS-IODE adjustment+enhanced-seed CN0 weighting/aligned replay exact sequence/MAXREF reference retry/pbslip/realtime SPP display parity/valsol+RAIM+robust seed/container L6 redirection-demux/weekref rollover-anchor/raw CLAS non-PPP decode/QGC embedded RTCM mirror/MADOCA L6D ret16 redirection/MADOCA L6E SSR ownership-update/QGC HAS-B2B correction redirection/MADOCA generic SSR positioning primitives/realtime PPP code conversion/satposs SSR orchestration/QGC RTCM multisystem MSM-ephemeris decode/realtime PMODE_PPP persistent shell/SSR zero-IODE sentinel+slip/fixed-GF fidelity/SSR-aware SPP seed+IFLC observed-code frequency/TGD+MADOCA ST7 URA/SSR measurement variance+process-noise interval+BDS generation clock-state+phase-windup sun-frame+maxinno disable-gate+udiono same-epoch reinit+phase-bias lifecycle/update_stat+default LAPACK filter+SPP LAPACK lsq+udbias frequency-ratio arithmetic+epoch-fixed tide/per-pass phase windup+clock-adjusted solution time+low-elevation exclusion propagation+postfit raw-residual selection+LAPACK host-kernel oracle portability+udclk solution-second roundtrip+prefit-vsat ordering+SPP valid-single ownership+invalid-row temporal scan/upstream reverse-dot+GF arithmetic+RTCM ephemeris scale literals+solid-tide arithmetic+eph2pos sincos+nutation arithmetic+SPP warm-start reinit+NMEA primary output+2ch correction-channel substrate+ddres merge primitive+measurement-merge epoch wiring+use_ch phase-bias lifecycle+facility lifecycle+OR retrieval/shared-grid lifecycle+pbreset nonlinear reassembly+phase-discontinuity lifecycle+pbslip persistent lifecycle+union row ordering+full-hour official 2ch matrix+full-hour official rt_clas matrix+rt_clas_sf1gap official matrix+rt_clas_rtcm3 official matrix+rt_clas sat_usage official matrix+rtkrcv_rt_empty_epoch official matrix+rtkrcv_rt_dgs_clas official matrix+rtkrcv_clas_l6gap official matrix+rtkrcv_handover 六案例 official matrix+rtkrcv_lg290p_madoca official matrix+rtkrcv_has official matrix+SBF GALRawCNAV HAS page staging/ret13 Reed-Solomon wiring+rtkrcv_lg290p_has official matrix+rtkrcv_pvs official matrix+SBF GEORawL5 decode/SBAS PVS consumption wiring+rtkrcv_rt harness-oracle 落地（RED 登记 realtime PPP-AR non-fixing 深水）+SOLQ_FIX output quality+AR get_wavelength observed-code frequency+postpos MADOCA SSR correction chain（input_qzssl6ef/update_qzssl6e/procpos_ppp_ssr——零历元→3656 rows coverage 对齐，AR/covariance/seed 残余在案）+**PPP-AR non-fixing 深水决胜**（resolve_correction CORR_AUTO inference+gen_sat_sd per-system/arsys/BD2-IGSO 结构移植——post-twin Q1 0→1120、first fix 11:11:55 vs upstream 11:11:17；fix-rate/系统差残余在案）+outsol dynamic timeform/timeu+`.stat` state-record/`$SAT` residual-status first slices 已落地：BnxReplay/bnx_epoch_to_obs/rtkrun+time-tag/strsync/rtksvrthread read-decode/epoch merge+五星座星历自取+真实 MALIB SPP 输出+L6 bank/global SSR/gridstat/current snapshot 即时入库+single-channel PPP-RTK filter 贯通——replay349 已转为常规 regression，122/122 `(Q,ns)` 与 upstream oracle 完全一致、max3d **0.000111m**；canonical lane 用 upstream-verified x2 pacing，x10 差异系 debug-build throughput 与 fixture tick0 burst 的 wall-clock 调度 artifact；UBX/SEPT/DGS/QGC CLAS container redirection、pattern demux 与跨周 weekref anchor regression 已落地——余：`.stat` PPP/RTK-mode state/SOLF_STAT、output management、empty_epoch lane SPP/RAIM numeric deep-water（mean3d 1.763m、upstream 5vs6 sats——iono 假说已证伪，分歧收窄至 RAIM/valsol numeric chain）、l6gap lane convergence-timing deep-water（first_fix 83s vs upstream 5s——前 5 历元数值一致、分歧精确在 epoch-6 AR 点、稳态 fix 结构一致，收窄至 correction-availability timing 或 AR validation numerics 未定罪）、realtime LNAV ion/utc subframe 提取+update_ionutc wiring（unproven candidate：无 oracle lane 证明行为分歧）、其余 55-test integration matrix 广度、B2B positioning consumption/SBF B2B receiver staging/HAS-PVS position-parity 收口（tail300 mean3d 0.137m 非逐位——wall-clock correction-vintage 类）、TCP console 功能面；streaming BINEX nav+obs decode、realtime future-orbit/IODE 星历选择与 causal CLAS tail-drop scheduling 已落地）
2. **ssr2obs/ssr2rtcm 生成侧移植**（规格+golden artifact 交叉验证链已备——vrs 全链复现最后缺环）
3. RTK 广度票：NF3 语义（per-frequency eratio）·QZSS 激活（脚手架待命）·Galileo 扩展·eclipse/RAIM 移植
4. madoca/has/b2b/igs 广度线（解码器+rtksvr correction ingress 在——MADOCA realtime PPP numeric display parity 已在 LG290P canonical lane 收口；剩余 upstream 26-test harness/持久化 oracle、HAS/B2B positioning consumption）
5. ppprtk 深水区：sf 单频·f9p 垂直 +25cm·l1cl5 稳态 0.108（独立机理）
6. ~~fix-and-hold~~ ✅ 结案（12-23）：minfix=1 逐位守恒实证——upstream 默认已启用——毒化机理随浮点质量修复死亡
7. 2023/ma10p 数据采集
8. postprocessing `claslib_ppp_rtk_2ch`/`l6mrg_1file` harness——realtime `rtkrcv_rt_clas_2ch` full-hour matrix 不能冒充 postprocessing variant；upstream post oracle 未采
9. ~~realtime rt_clas transient/nsat parity~~ ✅ 结案（12-24）：measurement-epilogue ns、DD-row-only vsat、failed-solution pre-reset position/reset 三刀收口；quality/nsat/RMC speed 3595/3595 exact，160030-160137 transient 67/67 display-position zero-diff，ordered exact GGA 3582/3595/RMC 3585/3595。残余不归入本项：161742 one-epoch correction-arrival phase difference（age upstream 5.0 vs Rust 0.0）与 fail-before-measurement-acceptance final-copy/reset 覆盖面，转 rtksvr realtime correction-input scheduling/output-boundary 后续诊断，不能声称 scheduler parity
10. speculative scaffold 审理：`rcvcmd/rcvevent` 两处重复 event-ring、内部 lifecycle 测试与若干非 official regression 已在 12-24 审计中降级；后续实现 TCP console 前按当前 `rtkrcv.c` 决定保留、重写或删除，不能继续把它们当 upstream parity 资产
11. realtime correction-input scheduling boundary 诊断：rt_clas 161742 one-epoch arrival-phase mismatch、sf1gap `::+2400` catch-up transition 与 rtcm3 162122/164717 相反方向 one-epoch age phase differences 均已登记；rtcm3 evidence 显示 upstream `timeget/timeset` 是 wall-clock+offset 而非 deterministic virtual clock，且差异方向相反，最强解释是 x10 realtime byte-arrival race，不是系统性 one-epoch offset。upstream/Rust byte pacing+bank arrival trace 仍可作为后续证据，不能声称 scheduler parity
12. realtime detailed `.stat` 剩余面：PPP dynamics `$VELACC`/TROPOPT_ESTG `$TRPG`、PPP IFLC positioning `$SAT` generation/full-hour residual-value exact oracle、RTK/VRS-RTK generic `rtkoutstat` state records、`SOLF_STAT` output stream；task86/task87/task88 已收口 PPP-RTK server-scoped lifecycle、`$POS/$VELACC/$TROP/$TRPG/$ION`、statlevel>1 `$SAT` residual-status first slice 与 observation-code ownership；task89 已收口 `rtkrcv_rt_clas_sat_usage_check` official matrix（PASS，six signal keys/count/coverage gates 全过），但不声称 full-hour residual-value exact oracle；task90 已收口 realtime PPP-mode no-dynamics `pppoutstat` state-record first slice（`$POS/$CLK/$TROP/$ION` direct upstream oracle+server wiring）；task91 已收口 supported realtime PPP-mode statlevel>1 `$SAT` residual/status first slice（EST/uncombined ownership+IFLC combined-code formatter direct oracle），但不覆盖 dynamics/TRPG/PPP-IFLC positioning lane/RTK-mode lanes
13. ~~PPP Doppler-rate slip detection/memory~~ ✅ 结案（12-25 task92）：upstream synthetic oracle（`/tmp/pppdopprobe.c` embed `mrtk_ppp.c`，未入库）锚定 clean/jump/gate-off/no-memory 四语义；`PppOptions.thresdop`、`PppSsat pt/ph`、`detslp_dop`（udbias 内 ssr 后 code 前）、`update_ssat_status` 非零相位 memory refresh 与 realtime/post conversion wiring 已落地。mean 累积必须在 detection loop 内（skip guards 之后）系 red-green 实证的上游结构细节。默认 0 无行为差，canonical 配置均未启用，conservation 结构性守恒+workspace regression 在案

## 方法学资产（跨会话复用）
- upstream 直跑地面真相法（`mrtk post -k conf` 直跑采收 .nmea.stat/.trace）——测量内容分歧的决定性裁判
- 残差指纹诊断：频率无关+星相关=几何/时标层·频率相关=测量层·常值偏移=整形混沌族
- 测量纪律：pos 行在 OUTPOS 文件非 stdout——判据必须读 pos 文件
- pos2nmea/compare_nmea/compare_nmea_abs --f5 判据工具链成熟

## 数据资产纪律
- /tmp 重启即清——输入数据 ~/.cache/mrtk-rs-data/ 持久——产出即收 ~/.cache/mrtk-rs-variants/
- conv157.l6=ch1 拷贝——157U harness 输入齐
