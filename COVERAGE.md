# COVERAGE — upstream 391-ctest reproduction matrix（2026-12-24 按 commit `62f07aa` 校正）

upstream `ctest -N` 全量分类（391 项，含 fixture setup/cleanup/selftest）与本仓复现状态对照。判据：upstream 官方 check 语义等价物在本仓可执行并通过。12-24 校正：此前 448/t_* 114 等数字属于过时侦察，不应继续引用。

## 总览

| 类别 | upstream 数量 | 复现状态 |
|---|---|---|
| utest 单元 | 79 | 🟡 textual audit：79/79 upstream utest source names 均至少有一个 Rust lane/reference；该审计不证明断言级一对一完备，别名/合并 lane 与断言粒度仍需逐项复核 |
| claslib_ppp_rtk 集成 | 44 | 🟡 主干四数据集判据过+**变体矩阵 6/9 PASS**（30s/alpha/qzs_ar_off/regularly/snrmask 全过——sf 深水区在案） |
| claslib_vrs_rtk 集成 | 38 | ✅ 基线 upstream 级复现（99.9% fixed/RMS 0.048/TTFF epoch1）——变体矩阵未启动（生成侧语义前提在案） |
| claslib_ssr2obs/ssr2osr | 11 | ❌ 生成侧未移植（规格在 NFREQ3_PLAN.md） |
| rtkrcv/rtkrcv_rt 实时 | 55 | 🟡 realtime shell 多刀落地（MALIB/CLAS/MADOCA 局部 oracle；NMEA RMC/GGA primary 已落地）——2ch measurement-merge fixed-nsat oracle+use_ch+facility+OR retrieval+pbreset reassembly+phase-discontinuity+pbslip persistent lifecycle+union row ordering 已落地；`rtkrcv_rt_clas_2ch` full-hour official matrix PASS（375.12s、3594 rows/lane、3547 fixed/lane、merge `(Q,ns)` 3594/3594 exact、abs p68 6.332cm/p95 7.174cm/fix 98.69%）；`rtkrcv_rt_clas` 2019 full-hour official matrix PASS（375.11s、fix 98.83%、abs p68 3.128cm/p95 4.668cm）；同 lane transient/nsat 已收口（quality/nsat/RMC speed 3595/3595 exact，160030-160137 display-position 67/67 zero-diff，ordered exact GGA 3582/3595/RMC 3585/3595；唯一 161742 correction-age one-epoch arrival-phase mismatch 是 realtime scheduling boundary）；`rtkrcv_rt_clas_sf1gap` full-hour official matrix PASS（135.12s、3594 rows、3 events/0 failed/max single+missing 0、RMC speed 3594/3594 exact；164130-164207 +2400 catch-up transition 是 scheduling boundary）；`rtkrcv_rt_clas_rtcm3` full-hour official matrix PASS（375.23s、3595 rows、official abs p68 3.109cm/p95 4.652cm/fix 98.83%/max 1.924m 与 upstream display 相同；quality/nsat/refid/RMC speed 3595/3595 exact，GGA ordered exact 3572/3595/RMC 3575/3595；162122/164717 相反方向 correction-age boundary 属 wall-clock byte-arrival race 类）；console/NMEA-GSA-GSV/SOLF_STAT 未落地；realtime PPP-mode no-dynamics `.stat` `$POS/$CLK/$TROP/$ION`+supported statlevel>1 `$SAT` first slice 已落地（PPP dynamics/TRPG/IFLC-positioning `$SAT` generation 未做）；`rtkrcv_rt_clas_sat_usage_check` official matrix PASS（common epochs 3576/3580=0.999、coverage E/G/J=0.994/0.939/1.000、六个 signal keys count diff 均在 ±1% 内）；PPP-RTK detailed `.stat` state-record lifecycle、statlevel>1 `$SAT` residual-status first slice 与 `ssat.code` observation-code ownership 已落地；其余 upstream 55-test integration matrix 未全建 |
| igs/igsrts | 26 | 🟡 主干复现——变体未逐项 |
| madocalib | 26 | 🟡 解码器+rtksvr L6D/L6E correction ingress 在——positioning consumption 的 const_iono_corr core+prefit integration、generic satpos_ssr/SSR corr_meas primitives、realtime code conversion+minimal persistent shell 已落地；LG290P realtime PPP 584/584 data rows 已与 canonical upstream oracle byte-for-byte 一致（position/Q/ns/covariance zero-diff）；upstream 26-test 集成 harness/持久化 oracle 未建 |
| has/has296 postprocessing | 10 | ❌ 同上 |
| b2b | 5 | ❌ 同上 |
| pvs | 10 | ❌ 未启动 |
| post_handover/fuzz/helper/fixture misc | 87 | ⚪ 未系统审计（post_handover 22、fuzz_replay 23、其余 fixture/helper/benchmark/tooling 42） |

以上类别计数合计 391，与 upstream commit `62f07aa` 的 `ctest -N` 总数一致；fixture setup/cleanup 计入对应或 misc 桶，因此该行数是官方测试面而不是独立行为断言数。

## claslib_ppp_rtk 变体矩阵（239Q 主干已 PASS）

| 变体 | upstream 定义 | 复现机制 | 状态 |
|---|---|---|---|
| ppp_rtk (base) | rnx2rtkp.toml 1h | rinex/binex 双车道 | ✅ 双 PASS（abs+rel） |
| 30s | 同配置 -ti 30 | TSTEP=30 门 | ✅ **PASS 116/120 fixed**（gate ≥100）——filter2_ 语义验证 |
| alpha | +alpha_0p1.toml 4min 窗 | ALPHAAR=0+TRACEAR | ✅ **逐字 PASS**——nb 序列与 upstream 一致（14/16·thres 5.93/5.20 逐值符 QF[0]）——selfreqpair 移植后闭合 |
| qzs_ar_off | +qzs_ar_off.toml 10min | .stat 落地+NO_QZSAR 门 | ✅ **全四项逐字 PASS**——freq3 归零·check 脚本原样——ddres qzs-skip 错植修复+selfreqpair 双闭合 |
| sf | rnx2rtkp_sf.toml signals L1-only | NF=1 门 | 🔴 FAIL——17.8m 垂直系统差——TCONST 假说终亡（对照实证 decay 非根因）——独立机理深水区 |
| snrmask | +snrmask_45.toml | SNRMIN 逐频率屏蔽+nsat 列 | ✅ **PASS**——upstream 脚本原样过（drop 2.17≥2.00·600 历元） |
| slip0 | （上游 ctest 列表在——CMakeLists 版本差） | — | ⚪ 待考证 |
| regularly | +rnx2rtkp_regularly.toml reset_interval=600 | REGULARLY=600 env 门移植 | ✅ **PASS**——5 resets·3570 恢复·check 脚本原样 |
| l1cl5 | rnx2rtkp_L1CL5.toml 频率选择 | 频率对可配置化+E5b 修复 | 🟡 分层——skip-90 PASS 0.110·abs 1σ PASS 7.42cm——残余收敛瞬态+稳态 0.108 |
| l1cl5_iono_ssr | +iono_comp_ssr.toml 2025 数据 | 同上+数据缺 | 🔴 |
| bnx | 0627239Q.bnx 直接输入 | binex 车道已在 | 🟡 端到端通——双链互差 0.182（upstream 1mm）——引擎/信号语义层深水区（输入链已平反） |
| 2023 | 0627044J.bnx 2023 数据 | 数据未采 | 🔴 |
| 2ch | 2025 双通道 -l6msg 1 | postprocessing `claslib_ppp_rtk_2ch` harness/判据未建；realtime sibling `rtkrcv_rt_clas_2ch` full-hour matrix 已 PASS（见 rtkrcv 行），不能冒充本 postprocessing variant | 🔴 |
| l6mrg_1file | 合并 L6 单文件 | 同上 | 🔴 |
| ma10p | MA-10P 接收机数据 | 数据未采 | 🔴 |
| st12 | ref_ST12 | — | ✅ 双 PASS |
| 022Q/157U | — | — | ✅ 主判据 PASS |
| f9p | ref_F9P0121a | f9p 车道 | 🟡 水平 cm 决胜——垂直深水区在案 |

## vrs_rtk 变体矩阵（基线已 PASS——变体未启动）

slip0/snrmask/st12/2ch(+empty+nsat)/l1cl5(+freq)/l1l2l5/nf5/gps_l1l5/qzs_l1l5(+gps)/interval_backward/slip_backward/refsat_retry(+obs)/resets_obs_facility/resets_obs_slip/facility——全部 🔴 未启动。基线双判据 PASS 系复现地基。

## 下一窗口价值序（12-24 持续校正——详 TASKS.md 队列）
1. 收敛瞬态跨引擎公共病+9 状态动力学手术（规格全档 NFREQ3_PLAN.md）
2. rtksvr/stream 子系统（55 个 upstream rtkrcv CTest 中目前 2ch、rt_clas+sat_usage、sf1gap、rtcm3 official matrix 已复现；aligned raw replay exact sequence/valsol+RAIM+robust seed/container L6 redirection-demux/weekref rollover-anchor/raw CLAS non-PPP decode/QGC embedded RTCM mirror/MADOCA L6D ret16 redirection/MADOCA L6E SSR ownership-update/QGC HAS-B2B correction redirection 已收口；剩余 `.stat` dynamics-TRPG/PPP-IFLC-positioning-`$SAT`/RTK-mode-state/SOLF_STAT、NMEA-GSA-GSV/output management、baseline/CLAS/handover/MADOCA/HAS/B2B/PVS integration matrix 广度、MADOCA upstream-test harness+持久化 oracle、HAS-B2B positioning consumption、SBF HAS-B2B receiver staging/PVS、TCP console 功能面）
3. ssr2obs 生成侧移植
4. sf/f9p 垂直/l1cl5 稳态深水区

- [x] **claslib_ppp_rtk_qzs_ar_off PASS（逐字·全四项）**（12-23）：J valid L1 1773·freq2 ratio 1.000·**freq3=0**·fix=0——check_vrs_qzs_freq.py --freqs 1,2 --no-fix 原样全过——selfreqpair 后 freq3 分歧闭合（原 1780→0 恰合 upstream）。复跑：`TE=600 NO_QZSAR=1`
- [~] **claslib_ppp_rtk_l1cl5——E5a 复活后分层判决**（12-23）：**E5b 覆写真凶修复**（`5|7→2` 合并映射——2025 多信号数据 E5b 鸠占鹊巢——upstream band7/8 无 CLAS 用途应弃）——E freq3 valid 0→**17087**·fixed 3488→3514·fix delta **PASS -2.00%**·abs 1σ **PASS 7.42cm**·TTFF 86s——**skip-90 一致性 PASS 0.110**——残余：全窗 RMS 0.181（收敛瞬态差——upstream 判据无 skip 含瞬态）+稳态 0.108（整形混沌族在案）+abs95 9.53 vs 9.0 咫尺——binex 绕行否决实证：**022 分歧在引擎/信号语义层非输入链**（binex 深水区降级）
- [~] **claslib_ppp_rtk_l1cl5（2025/022 首复现）**（12-23 binex 直链）：fixed 3488/3600（96.9%）·abs F5 1σ **PASS 8.54cm**/95% FAIL 11.0·consistency RMS 0.203 FAIL——量级与 binex 输入链常值偏移一致——**binex 深水区升格为 2025 家族关键路径**（022 无 rinex 原生数据）——绕行道：upstream convbin 转换+rinex 已验证车道（复跑在跑）
- [x] **vrs 车道 fixhold 启用后终审**（12-23 午）：RMS 0.0513·fix delta -0.92%·missing 0——三判据全 PASS——upstream 默认配置（fixhold minfix=1）启用下守恒实证
- [x] **master 终态终审**（12-23 收官——含 selfreqpair+E5b+TS/regularly+TCONST 全链）：RMS **0.066304** 逐位复现·fixed 3515·三判据全 PASS——确定性复现+全链回归净实证
- [x] **base 车道 selfreqpair 终审**（12-23 全小时）：RMS **0.0663** vs ref_L6（原 0.0686——改善 2mm）·fixed 3515 一致·fix delta +0.00%——fidelity 修复非但守恒且向上游参考收敛——TSTEP=30 探针 107-vs-116 差系小窗噪声（全小时无差异实证）
- [x] **claslib_ppp_rtk_alpha PASS（逐字）**（12-23）：selfreqpair 移植后 nb 序列与 upstream 地面真相完全一致（14/16·thres 5.93/5.20 逐值符 QF[0] 行）——`grep -c "nb=14 thres=5.93"` = 55 ≥1——upstream 检查原样通过。复跑：`TS=2260 TE=2500 ALPHAAR=0 TRACEAR=1`，upstream 对照 `.nmea.trace` 同窗口 nb=14/16 实证
- [x] **claslib_ppp_rtk_regularly PASS**（12-23）：5 resets fired·29 Single→3570 Float/Fixed recovered——check_regularly_reset.py 原样 PASS——REGULARLY=600 env 门移植（upstream opt->regularly 语义：全状态清零+Single 历元+跳测量更新+重收敛）
- [~] **claslib_ppp_rtk_bnx——binex 输入链深水区立案**（12-23）：upstream 双参考互差 **1mm**（ref_L6 vs ref_L6_bnx——双链语义同一）——我方 rinex 0.066 vs binex 0.162·**双链互差 0.182**——binex 直解器引入系统差定罪。嫌疑面：信号槽位映射/码选择偏好/SNR 尺度/小数秒语义/相位处理。fixed 3515 一致——精度链非可用性

剖析进展（12-23）：分歧指纹=**近常值 3D 平移**（E+11/N-10/U-14cm·std 2-16mm·缓漂）——整形模糊度锁定差族。已平反：测量值逐位一致（G16 P/L 双源同一）·时间戳整数·GLONASS 虽多出 8 星但 vsat 全 0（不入滤波）。在案嫌疑：**SNR 舍入差**（binex 37.20 vs rinex 37.25——加权微差→收敛路径分歧→边界模糊度不同整数锁定——混沌放大非 bug 族——upstream 双链输入逐位一致故 1mm）

深化（12-23）：upstream binex 解码与我方逐位同构（U1×0.4+bits×0.1——0.1 步进）——**37.25 不可能由该解码器产出**——rinex 的 0.25 步进值必另有来源（记录子型/convbin 路径差）——SNR_UNIT=0.001 无量化——疑链转向 convbin 转换层数据源。pragmatic 绕行已验：upstream convert 产 rinex→已验证车道承载 2025 家族：binex 车道端到端 3514/3599 fixed——vs ref_L6_bnx RMS 0.142 FAIL（fix delta -0.03% PASS）——lane-vs-reference 分歧待隔离（base 车道同法对照在跑）
- [x] **sf 深水区 TCONST 假说终亡**：TCONST=10 半窗 RMS 17.8m 不变——Gauss-Markov decay 系 fidelity 必要非 sf 根因——sf 深水区独立机理在案

## [归档] QZSS L5 分歧——已破案已修复（selfreqpair，见 alpha 条目）；原始调查记录：
- 实证：我方 freq3（L2 槽）valid 记录 1780——upstream 判据期望 0
- 数据侧：rinex J 含 L2X 观测——数据存在
- 机理疑链：sf-doc 2.1——CLAS 偏差无效的频率被丢弃（upstream L2 或无匹配偏差）——我方或错误应用偏差/或偏差匹配语义分歧——**影响 base 车道测量内容**——高优先调查项
- qzs_ar_off 行为断言（--no-fix）PASS——freq3 系唯一 FAIL 项

## [归档] QZSS L5 fidelity 分歧——地面真相采收（12-23 upstream qzs_ar_off 直跑）——已结案：selfreqpair 机制移植
- upstream $SAT 实证：QZSS valid = freq1(1C)+freq2(2X)——**L5(5X) vsat=0 被弃**——尽管 SNR 47.5 强信号
- 我方：freq1+freq2+freq3 三频全用——**L5 测量内容分歧**（fidelity violation 无论精度影响大小）
- freq 索引语义=频段索引（L1/L2/L5=1/2/3）——Galileo 实证 freq2 空槽（rinex 仅 L1+L5）
- 疑链：CLAS QZSS 改正掩码 [1,18,26]——L5 偏差或无效/或匹配链分歧——待查：rinex 5X→内部码映射+exact/fallback 有效性门差异
- 影响界：base 车道 cm 级 PASS——有界但须修复
