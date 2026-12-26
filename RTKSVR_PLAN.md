# rtksvr/stream 子系统实施规格与执行日志（2026-12-23 侦察定稿，2026-12-25 校正）

> 本文混合了实施规格、车道执行日志和历史残余。若与 `TASKS.md`/`COVERAGE.md` 冲突，以这两份当前快照为准；若与 `ledger.md` 最新条目冲突，以 ledger 为准。注意：多个已入库 oracle 的 provenance 是 `main @ 62f07aa`，在按 develop 锚 `b9bf8206` 重采或证明一致前均为 provisional oracle。

## upstream 测试面（锚 `develop @ b9bf8206`：60 个 rtkrcv 族 CTest）

| 族 | 测试数 | 数据/配置 | 判据 |
|---|---:|---|---|
| console/control | 5 | TCP console/status/reset/stop 等控制面 | upstream 行为测试 |
| rtkrcv_rt 基线 | 3 | MALIB SBF 回放 x10·conf/malib/rtkrcv.toml | 行数 ≥90% 参考+fix/位置+sat_usage |
| CLAS realtime 族 | 22 | 2019/2025 CLAS L6 回放·2ch/merge/sf1gap/rtcm3/empty/dgs/l6gap | tag_sync/abs/sat_usage/nsat/fix-recovery/empty-epoch 多判据 |
| MADOCA/HAS/B2B/PVS realtime 族 | 13 | LG290P/G5P3/SBF 改正流回放 | position/fix+sat_usage 多判据 |
| handover 族 | 17 | 2026 DOY286 五个 15min CLAS handover 窗口+merge lane | position/fix+sat_usage 多判据 |

校正：2026-12-24 版曾按 `main @ 62f07aa` 误认为没有 console CTest；在 develop 锚 `b9bf8206` 下，`rtkrcv_console`、`rtkrcv_status_rtcm`、`rtkrcv_console_slots`、`rtkrcv_console_reset`、`rtkrcv_console_stop` 均在 60-test matrix 内。`run_rtkrcv_test.sh` 的 replay 收束仍主要用 SIGTERM，不用 console 停止。

## 关键机理（upstream run_rtkrcv_test.sh+rtkrcv.c 采收）
1. **文件流回放**：speed=x10 wall-clock pacing——观测/改正流按时间戳乘以速率回放——引擎消费系真实实时调度（非 post 预加载）
2. **工作目录隔离**：每 run 独立 cwd——rtkrcv.nav 读写竞态规避
3. **conf 补丁机制**：输出路径/回放速度/toml overrides 注入临时 conf
4. **控制台**：`rtkrcv.c` 支持 TCP telnet console；CTest 只为并发 replay 分配不同端口，并不通过 console 收束或断言。真实命令面是 start/stop/restart/status/stream/satellite/observ/navidata/ssr/error/option/set/load/save/log/shutdown 等，不存在 upstream `reset`/`slots` console command
5. **判定**：输出稳定（10s idle）或 timeout 300s——行数 ≥90% 参考

## 我方现状（12-24 校正）
- mrtk-rtksvr 已非骨架：time-tag file replay、多流同步、server-thread 输入 decode、SBF/BINEX/RTCM 导航与观测消费、realtime SPP/PPP/PPP-RTK persistent shell、CLAS/MADOCA correction ingress 与 NMEA RMC/GGA primary output 已落地
- 已有 high-value oracle：MALIB realtime SPP token parity、CLAS aligned 122/122 `(Q,ns)` exact、LG290P realtime MADOCA PPP `.pos` 整文件 byte-identical、2025 2ch full-hour official matrix PASS、2019 `rtkrcv_rt_clas` full-hour official matrix PASS（quality/nsat/RMC speed 3595/3595 exact，early transient display-position zero-diff，ordered exact GGA 3582/3595/RMC 3585/3595；唯一 161742 correction-age one-epoch arrival-phase mismatch 是 realtime scheduling boundary）、`rtkrcv_rt_clas_sf1gap` full-hour official matrix PASS（3 events/0 failed；164130-164207 catch-up transition 是 scheduling boundary）、`rtkrcv_rt_clas_rtcm3` full-hour official matrix PASS（official absolute display metrics 与 upstream 相同；quality/nsat/refid/RMC speed 3595/3595 exact，GGA ordered exact 3572/3595/RMC 3575/3595；162122/164717 相反方向 correction-age boundary）
- 主要缺口转为输出管理残余（`.stat` dynamics-TRPG/RTK-mode state/SOLF_STAT、extended NMEA/XYZ/ENU）、upstream 60-test integration matrix 广度、B2B positioning consumption、网络 stream/console 功能面与 correction-input scheduling parity


**rtkrcv_rt_clas_sat_usage official matrix 状态（12-25 落地）**：
- upstream post-processing twin oracle 已按 CMake 命令用 commit `62f07aa` 采收并 gzip 入库：`tests/data/clas239_full/claslib_ppp_rtk_post_2019239.stat.gz`，raw SHA256 与命令在 adjacent `.stat.provenance`；Rust artifact regression hash-lock raw payload
- `check_sat_usage.py` gates 已移植到 `tests/sat_usage_helper/mod.rs`：valid `$SAT` rows keyed by `(system,slot,observation code)`，common-epoch ratio、per-system satellite-epoch coverage、in-use share/count、count tolerance 与 `--require-code` 语义一致；`golden_rtksvr_sat_usage_utest.rs` 复现 upstream selftest 的 identical/other-code/slot-unused/system-missing/no-code/short-replay/iono-free cases
- full-hour `clas239_fullhour_official_matrix` 现在以 upstream `rtkrcv -r 2` 等价方式在 `rtksvrstart` 前打开 statlevel2 `.stat`、stop 后 close；同一次 release x10 lane 同时执行 primary-output absolute gates 与 sat_usage compare
- Rust execution PASS in 375.49s：common epochs 3576/3580=0.999，coverage E/G/J=0.994/0.939/1.000，六个 keys E1 1X/E3 5X/G1 1C/G2 2W/J1 1C/J2 2X count diff 均在 ±1% 内；执行证据在 `sat_usage_matrix_execution_2026-12-25.txt`
- boundary：该 matrix 是 valid-row key/coverage/count gate，不比较 residual values；PPP dynamics/TRPG/IFLC-positioning `$SAT` 与 RTK-mode `.stat`、`SOLF_STAT` 仍未做

**sat_usage matrix 扩展状态（12-25 落地，7 条 lane PASS + 2 条 RED 定量登记）**：
- oracle 采收链全部按 upstream CMake 命令用 commit `62f07aa` 执行并 gzip+provenance 入库：has（convert+l6extract 13838 valid HAS records exact）/pvs（convert 2599 MT32 frames exact）/b2b（l6extract 13996 GEO records exact）/rt-malib（post twin）/handover×5（run_handover_post.py 全自动链：convert+l6extract per-PRN+manifest channel concat+post）
- helper 泛化：`sat_usage_helper::compare_rt_stat_with_upstream_post_at(stat, oracle_rel_path)`，clas239 原调用守恒
- **PASS**：has（E/G keys 全 +0.000，coverage 0.997/1.000）、pvs（E/G 1C+5Q keys 全 +0.000）、handover×5 d9c_m/d9c_s/mcla_a/mcla_e/mcla_o（全部 keys 在 5% tolerance 内，多数 +0.000；system coverage 0.976-1.000）
- **rt-malib R coverage 已收口（task98）**：根因定罪为 SBF GLORawCA(4026) 解码缺失——MALIB obsnav 流 GLONASS 星历仅以 raw-string 帧下发（30818 帧），upstream 经 decode_glostr 得 tb 族 iode 过 update_ssr 门；GLONav(4004) decoded block 完全缺席且其 wire iode 885 族（tb×15）永不匹配 MADOCA 改正 tb-index iode。移植后 rt lane sat_usage **PASS**（R coverage 0.929、keys 全 +0.000），rms3d 0.1142→0.0431、fix 32.34%→72.72%；fix-rate drop -11% 残余已更新登记（ledger）。b2b `C1 2I+6I count diff -0.116` FAIL——与已登记 C33 categorical-exclusion deep-water 定量一致（缺一颗 GEO/IGSO 卫星全小时的使用计数）；system coverage 1.000 ok。两 lane 的 sat_usage 比较已重排到 position gates 之前执行，确保证据收集不受已登记 position deep-water 阻断
- harness 模式：各 lane 在同一次 replay 中以 upstream `rtkrcv -r 2` 等价方式打开 statlevel2 `.stat`，stop 后 close 再比较


**l6gap integration matrix 状态（12-25 落地，convergence divergence 登记）**：
- upstream fixture/gate semantics 已移植：dataset clas_l6gap-v1 live mosaic-G5 capture hash-lock 入库，`check_clas_l6gap.py` 行为精度五门在 `golden_rtksvr_l6gap_utest.rs` 复现；upstream oracle（informational，upstream 明示 non-bit-reproducible 无 RMS gate）入库
- GLORawCA(4026) 修复后复跑：first_fix **83.0s→14.0s**（upstream 5.0s）、fix_rate **0.9837 vs upstream 0.9838**、max_herr 0.042 vs 0.052、misfix 0、max_gap 2.0；official gates PASS 且精度面实质对齐
- boundary：残余 14s vs 5s 是 correction-availability/lock-counting startup timing 量级，不再作为独立 83s convergence deep-water；详见 ledger 2026-12-25 GLORawCA/l6gap 条目

**lg290p integration matrix 状态（12-25 落地）**：
- upstream fixture/gate semantics 已移植：lg290p-v1 单端口 stream hash-lock 入库（`crates/mrtk-rtksvr/tests/data/rtksvr_lg290p/`）；`check_has_ppp.py` 四门在 `golden_rtksvr_lg290p_utest.rs` 复现；upstream oracle（informational）入库
- lane PASS：epochs 584/585 vs upstream 584、qbad 0、h95 0.153/v95 0.433、mean_ns 28.9；x10 pacing 下历元计数 run-to-run 非确定（wall-clock race 类，与 upstream 自身 x1/x10 差同量级）——byte-exact parity 证据沿用 ledger task68 x2 验证

**handover integration matrix 状态（12-25 落地）**：
- upstream fixture/gate semantics 已移植：handover-v1 五窗口切片+manifest hash-lock 入库（`crates/mrtk-rtksvr/tests/data/rtksvr_handover/`，sha256 pinning 在 `.provenance`+fixture contract test）；`check_handover.py` 行为判据全套（pre-fix-rate/recovery/nonfix/nsat/max-gap/first/herr）在 `golden_rtksvr_handover_utest.rs` 复现；upstream oracle（informational non-bit-reproducible）入库
- 六案例全部 PASS 且形状与 upstream exact：epochs 890/884/885/867/864/867、first 10/16/15/33/36/33、nsat 15/16/15/14/13/14 全 exact；mcla_a recovery 29s vs upstream 115s（均在门内，non-bit-reproducible 容差）
- 红绿实证修复三个 decode fidelity 缺口：SBF 4022/4023 Galileo F/NAV+I/NAV raw-page decode 全新移植（`mrtk-nav/galinav.rs`+sbf wrappers）、gst2time 1024-week offset、MeasEpoch type-2 LLI/lockt+SNR 存储
**has integration matrix 状态（12-25 落地）**：
- upstream `rtkrcv_has`（#473）fixture/gate semantics 已移植：has-v2 一小时 SBF hash-lock 入库（`crates/mrtk-rtksvr/tests/data/rtksvr_has/`）；`check_has_ppp.py` 四门（availability/Q=6/h95-v95/mean-ns）在 `golden_rtksvr_has_utest.rs` 复现；upstream oracle（3538 epochs、h95 0.153、v95 0.273、mean_ns 11.85——精确复现 upstream CMakeLists 记载值）入库
- 前置 decode 缺口已修：SBF GALRawCNAV(4024) HAS page staging（decode_galrawcnav 移植）+ rtksvr ret13 Reed-Solomon 页收集 wiring——mosaic raw SBF 流的 HAS 端到端贯通
- lane 结果：official gates 全 PASS——epochs 3538/3538 exact、qbad 0、mean_ns 11.85 exact、h95 0.148 vs upstream 0.153、v95 0.407 vs 0.273（门内）；(Q,ns) mismatch 仅 8/3538 集中 20:52 小窗口（race 类）；位置 tail300 mean3d 0.137m 非逐位——wall-clock correction-vintage 类登记
- rtkrcv_b2b 已落地 harness+oracle+fixture（12-25）：SBF BDSRawB2b(4242) staging/redirect、BDSCNav1(4251) B-CNAV1 decode、upstream fresh oracle（3451 epochs 精确复现 documented replay）入库；**lane RED 登记**：C33 categorical-exclusion deep-water——证据链见 ledger（输入/星历/改正流/改正应用全 bit-identical，分歧隔离于 PPP engine per-satellite bookkeeping）；seleph CMP sel==1 type-2/3 unconditional filter fidelity fix 随刀落地
- rtkrcv_pvs 已落地并 **GREEN**（12-25）：SBF GEORawL5(4021) decode 移植（`decode_georaw` band L1/L5、226-bit DFMC frame 提取）+ rtksvr ret==3 SBAS 消费接线（band L5 + correction==southpan-pvs → `sbsupdatepvs` 直写 nav_ssr_ch）+ PPP corr_meas PVS 分支（无 bias、测量直通、float ambiguity 吸收）+ fixture/oracle 入库。**红绿实证修复 svid2sat SBS canonical numbering bug**（旧 `sbs_satno` 用 GLO 24-slot 且漏 IRN band——svid122 得 sat168=CMP63 而非 sat185=SBS122——导致全部 GEO frame 静默丢弃）；upstream oracle（3498 epochs 全 Q6）入库。lane 结果：3498 epochs 与 upstream exact、ratio 0.983、qbad 0、mean horiz 0.086/3d 0.283（门 0.30/0.60）、**(Q,ns) zero mismatches vs oracle**；位置 tail300 mean 0.137m 属 wall-clock correction-vintage 类（float PPP 不逐位）
- rtkrcv_rt 已落地 harness+oracle+fixture（12-25）：MALIB 一小时双 SBF replay、upstream post-twin oracle 与 replay oracle 入库。早期“完全不 fix”红灯已被后续修复推翻：GLORawCA 后 rt lane sat_usage PASS、rms3d 0.0431、fix 72.72%；同宿主 upstream replay 约 69%。残余是同宿主 rust fix 2215 vs upstream 2509 的 PPP-AR numerics deep-water，不是卫星可用性或总体位置精度缺陷；详见 ledger task98/task101
- rtkrcv_lg290p_has 已落地（12-25）：同一 lg290p fixture+run_gal_has.toml conf 变体（QGC receiver-recovered ret18 path）——official gates PASS：591 epochs ratio 0.985、qbad 0、h95 1.049、v95 0.495、mean_ns 11.7
- remainder：B2B positioning consumption（C33/count 缺口）、HAS/PVS position parity 的 correction-vintage 残余、network stream/console 功能面与 output management。

**dgs_clas integration matrix 状态（12-25 落地）**：
- upstream fixture/gate semantics 已移植：dataset ma10p_dgs-v1 五分钟切片 `D203329g_5m.{rtcm3,dgs}` 与 upstream-generated replay time tags hash-lock 入库（`crates/mrtk-rtksvr/tests/data/rtksvr_dgs/`，tarball/payload sha256 在 `.provenance`）；`check_dgs_replay.py` 三门（min-epochs 270/first-fix 60/min-fix 200）在 `golden_rtksvr_dgs_clas_utest.rs` 复现，并加 captured upstream oracle（committed `upstream_oracle.pos`）epoch-set、`(Q,ns)` 序列与 quality histogram 钉扎
- 前置 fidelity 缺口红绿修复：`outsol` 原是 hardcoded calendar 且不接收 opt——upstream `outpos` 的 timef/times/timeu 动态语义（TFTOPT `0:tow,1:hms`、timeu clamp、UTC/JST conversion、week+tow week-end carry）与 `opt2sep`（empty sep→space、`\t` literal→tab）已落地；缺的 separator 曾让 week/tow 粘连导致 checker 字段错位（0/0/0 红）——修复后 lane 即绿
- lane 结果：295 epochs、fix/float/single 285/5/5、first fix 11.0s 与 upstream oracle 完全一致；295/295 epoch-set、0 `(Q,ns)` mismatch、288/295 行 byte-exact、mean3d 0.0000m/max3d 0.0001m
- boundary：7/295 行 height 末位差 0.1mm（50.5303 vs 50.5304 类），其余字段（lat/lon 9 位小数与全部 covariance）一致——与既有 lanes 同类的 display-rounding 边界，已在 harness 以 max3d<1mm tripwire 钉扎；postpos legacy path 的 `outsol` 固定默认包装保持守恒，body 字段 separator 在 sep≠space 时仍非动态（无 in-scope lane 使用，登记为 remainder）

**empty_epoch integration matrix 状态（12-25 落地）**：
- upstream fixture/gate semantics 已移植：dataset `rtksvr_empty-v1` mosaic-G5 SBF rover-only slice hash-lock 入库，`check_rtksvr_empty_epoch.py` 四门（strictly increasing/no-inside/min-before-30/min-after-30）在 `golden_rtksvr_empty_epoch_utest.rs` 复现，并加 upstream oracle epoch count 133 钉扎
- 红绿实证：Rust SBF decoder 缺 4017 GPSRawCA wire 导致零解（0 GGA）；补一行后 lane 133/84/49/0/0 与 upstream oracle 完全一致，输出句型构成（798 行、6 句/历元含 extended GSA/GSV）也一致
- boundary：GGA 位置不 exact（mean3d 1.763m）。早先 LNAV ion/utc 假说已被证伪；当前嫌疑收窄到 RAIM/valsol numeric chain，official gates 行为面已 exact

**rtcm3 integration matrix 状态（12-24 落地）**：
- upstream-generated `0627239Q.rtcm3/.tag` 与 compressed upstream output oracle 已 hash-lock 入库；fixture unit coverage 固定 message counts/tag monotonicity/hash，full-hour lane 用 separate child process 复现 upstream x10 official line-count+F5 absolute gates
- Rust full-hour PASS in 375.23s：3595 rows，abs p68 0.03109m/p95 0.04652m/fix 98.83%/max 1.924m，与 captured upstream oracle display 完全相同；执行证据在 `crates/mrtk-rtksvr/tests/data/clas239_full/rtcm3_matrix_execution_2026-12-24.txt`
- 三个真实 fidelity 根因已红绿修复：RTCM decoder signal-plan propagation（QZSS L2/L5、Galileo E5a/E5b slot swap）、CLAS `qzs_l1_claslib` signal priority（QZSS L1C vs L1X）、upstream `obsd_t.D` float quantization（RMC speed）。修复后 upstream/Rust first-three-epoch decoded observations 在 probe display 文本上逐行一致
- direct comparison：quality/nsat/refid/RMC speed 3595/3595 exact；correction age 3593/3595 exact（162122 与 164717 相反方向）；both-fixed mean horizontal 0.244755mm，max 0.367522m at 164717，离开两处 boundary +/-90s 后 mean horizontal 0.006949mm。残余属 wall-clock byte-arrival race 类 scheduling boundary，不能声称 scheduler parity

**realtime detailed `.stat` state-record first slice 状态（12-24 落地）**：
- upstream 勘察定论：`rtkopenstat/outsolstat/swapsolstat/rtkclosestat` 是 process-global C state；`INT_SWAP_STAT=86400s`，按 replay-adjusted `timeget`+`reppath` 日切档；`outsolstat` 在 `rtkpos` positioning branch 内、normal `writesol`/replay-clock adjustment 前调用；`rtkoutstat` 对 PMODE_PPP_RTK dispatch 到 `ppprtk_outstat`
- Rust ownership adaptation：`SolStat` server-scoped（不复制 upstream process-global `fp_stat/file_stat/time_stat/statlevel`），公开 open/write/close；`process_positioning` 在每次 rover-epoch positioning branch 后、`writesol`/`timeset` 前写 detailed stat
- PPP-RTK state records 已落地：`$POS/$VELACC/$TROP/$TRPG/$ION`；fixed 时 `$POS` 与 iono state 按 upstream 选 `xa`，covariance 仍读 float `P`；velocity/acceleration covariance 后六项按 upstream 硬编码零
- shared `ssat` ownership 已补齐第一刀：SPP seed 把 upstream `pntpos` 的 `vs/az/el` 传入 PPP-RTK engine；formed phase DD rows（reference+member）标 scalar `vs`；realtime lane 不再让 SSR-corrected measurement azel 覆写 SPP-propagated geometry（direct engine harness 仅保留无 SPP 时的 fallback）
- statlevel>1 `$SAT` residual-status first slice 已落地：Rust `SsatAr` 现在显式拥有 upstream `resp/resc/snr/slipc/rejc`；ddres FST/SND/TRD 每 pass 先清后写 member residuals，postfit/fixed validation rejc 只按 dispersive/non-dispersive rejection 递增，rover raw SNR 与 fix/slipc epilogue 只在 engine final epilogue 到达时提交。task88 已纠正 task87 误判：upstream PPP-RTK zdres 会把 valid raw measurement 的 receiver obscode 写入 shared `ssat.code`；`$SAT` trailing observation-code field 可为 `1C/2W/...` 等非空值
- oracle/red-green：direct upstream C probe（commit `62f07aa`、同 compile flags，临时 probe 未入库）固定 float/trop/fixed state strings 与 synthetic `$SAT` exact rows；`golden_outstat_utest` state/row oracle 逐字符串一致；server-owned file exact-output test、statlevel2 row wiring、daily `reppath` swap unit、SPP propagation seam、formed-DD scalar-vs regression、真实 2019239Q PPP-RTK epoch 经 `process_positioning` 写 `$POS/$ION/$SAT` 且 SNR/residual 非零、valid `$SAT` rows trailing observation-code 非空均绿
- boundary：PPP-mode dynamics `$VELACC`/TROPOPT_ESTG `$TRPG`/IFLC-positioning `$SAT` generation、RTK/VRS-RTK state output、`SOLF_STAT` output stream、extended NMEA 仍未做；`rtkrcv_rt_clas_sat_usage_check` official matrix 已由 task89 收口，但它是 valid-row key/coverage/count gate，不是 full-hour residual-value exact oracle。`$SAT` exact value oracle 仍是 direct synthetic C probe，real-data evidence 是 ownership/nonzero/nonempty-code 与 sat_usage/captured-upstream valid-map parity。upstream process-global lifecycle 与 Rust server-scoped ownership 是有意结构差异，不能冒充 bit-level C ownership parity；若 `pntpos` estimation failure 使 Rust solver 返回 `None`，当前不会传播 partial ssat geometry，该 edge 未 oracle 定罪

**realtime PPP-mode `pppoutstat` first slice 状态（12-25 落地）**：
- upstream 勘察定论：`rtkoutstat` 对 `PMODE_PPP_KINEMA/STATIC/FIXED` dispatch 到 `pppoutstat`；SOLQ_FIX 时 state values 选 `xa`、standard deviations 选 `Pa`，其余 nonzero quality 选 `x/P`；`$CLK` 只写前两个 system-clock states 并按 `m*1e9/CLIGHT` 左到右转换；`$ION` 只在 `ionoopt==IONOOPT_EST` 且 `ssat.vs`、float-state iono nonzero 时写
- Rust formatter/wiring：`mrtk_ppp::outstat::ppp_outstat` 已落地 `$POS/$CLK/$TROP/$ION`；rtksvr `write_solution_stat` 对三个 PPP modes 写 server-scoped detailed stat。SPP seed 现在把 upstream `pntpos` 的 az/el 一并传入 PPP shared `ssat`，每历元先清零再覆盖，供 `$ION` geometry 使用
- direct oracle/red-green：临时 `/tmp/pppoutstatprobe*.c` 链接 upstream commit `62f07aa` `libmrtklib.a`（同工作区 compile flags，probe 未入库）；nonfixed(SOLQ_PPP)/fix 的 `$POS/$CLK/$TROP` 与 iono `$ION` synthetic rows 已逐字符串锚定。formatter seam 先 compile-red，rtksvr server-file wiring 先红（空文件）后绿；existing PPP shell/PPP-RTK solstat tests 守恒
- boundary：本刀只覆盖 Rust 当前 no-dynamics NP=3/NC=7/NT=1 PPP layout。upstream dynamics `$VELACC`、TROPOPT_ESTG `$TRPG`、PPP IFLC positioning `$SAT` generation、RTK/VRS-RTK generic `rtkoutstat`、`SOLF_STAT` 与 postprocessing `.stat` 未做；supported EST/uncombined PPP `$SAT` rows 与 IFLC combined-code formatter 已由 task91 另收口，但没有 full-hour PPP `.stat` oracle，不能声称 real-data state-value parity


**realtime PPP-mode statlevel>1 `$SAT` first slice 状态（12-25 落地）**：
- upstream 勘察定论：`ppp_res` 每 pass 清 `vsat/code` 但不清 `resp/resc`；生成的 residual 在 prefit rejection 前写入 shared `ssat`（phase→`resc`、code→`resp`），只有 surviving phase row 标 `vsat` 并记录 receiver obscode。`rejc` 按 measurement kind `j%2` 计（slot0 phase、slot1 code，不是 per-frequency）；`update_stat` 保存每个输入 row 的 raw SNR、按 final-pass `vsat` 维护 lock/outc，并在 epoch `slip&3` 时递增 cumulative `slipc`。`outsolstat` 在 PPP IFLC 时只写一行并用 `code0+codepair` 尾字段
- Rust ownership/formatter：`PppSsat` 显式新增 `resp/resc/snr/slipc/rejc/code`；`ppp_res` 按 final-pass ownership 写 residual/vsat/code/rejc，`update_ssat_status` 写 SNR/lock/outc/slipc；`ppp_satstat` 落地 upstream non-IFLC dual-frequency rows 与 IFLC combined-code formatting；rtksvr statlevel2 对三个 realtime PPP modes 追加 `$SAT`
- direct oracle/red-green：临时 `/tmp/pppstatsatprobe.c` embed upstream `mrtk_rtkpos.c`（commit `62f07aa`、同 compile flags，probe 未入库）；synthetic G07 non-IFLC dual rows 与 IFLC `1C+2W` row 逐字符串锚定。formatter seam 先 compile-red（缺 `ppp_satstat`/fields），rtksvr server statlevel2 wiring 先红（无 `$SAT`）后绿；`ppp_res` residual/code/rejected-residual/prefit+postfit rejc regression、SNR/slipc epilogue regression 与真实 MALIB-SBF PPP `process_positioning` seam（real rows nonzero resp/resc+vsat+SNR+nonempty code）均绿；postfit rejc 与 rtksvr IFLC combined-row wiring 均以 temporary mutation 先红后绿复核
- conservation：canonical LG290P realtime x2 replay（584/584 rows）vs warm canonical upstream mean3d 2.7mm/max17.8mm，落在上游自身 run-to-run scatter 内（run1 vs orig mean3d 5.0mm/max30.8mm、573/586 lines differ）——wall-clock correction-arrival race 类边界（TASKS item11），非本刀回归；本刀新增字段均不被 solver 消费（写入+outstat 读取 only）
- boundary：exact oracle 是 direct synthetic C probe；没有 full-hour realtime/post PPP `.stat` residual-value oracle。当前 Rust PPP positioning 是 EST/uncombined fixed layout，IFLC combined-code trailing formatter 已验证但 PPP-IFLC positioning `$SAT` generation 未实现；PPP dynamics/TRPG、RTK/VRS-RTK generic `rtkoutstat`、`SOLF_STAT` 与 postprocessing `.stat` 仍未做；`update_stat` 的 `pt/ph` Doppler-slip memory/`detslp_dop` 属 solver fidelity，仍不在本刀

## 分期实施

### P1——文件流回放核心（行为骨架）✅ 主体落地（12-23）
- BnxReplay 迭代器：文件序帧+obs 时间戳 pacing（测试绿——3600 历元单调/跨度精确）
- bnx_epoch_to_obs 中间件提取（ppprtk harness 重构——300 历元逐位守恒实证）
- rtkrun 端到端：流式消费→SPP→pos——239Q 3598 历元贯通
- 残余：conf/toml 加载·rinex 流支持·多引擎接线（PPPRTK 引擎流式化改造——状态跨历元存续系 P2 前提）

### P2——多流同步+改正流（第一刀落地 12-23）
**已落地——文件流同步底座**：
- `STR_FILE` 真读写接通（原先仅打开句柄，`strread/strwrite` 恒 0）
- upstream time-tag 回放：`::T`/`::+start`/`::x speed`/`::P=4|8` 解析、tag 头/记录读写、master tick 门控、EOF 释放尾部
- upstream 回放时间框架：`timeget/timeset/timereset` 进程级偏移已补入 core；读取 tag 时重置到采集时刻，按 tag tick 推进，供解码/rtcm 时间戳同帧
- `strsync` 正典语义：stream0 rover 为 master，stream1/2 为 slave，按 tag 初始 tick 差偏移；`rtksvrstart` 已接线
- 测试：time-tag 窗口/`+start` 偏移/master-slave 角色与符号偏移/tag 写出布局/plain RW 全绿；rtksvr lifecycle 增 input_sync 集成车道
- 延期在案：路径关键字展开（`reppath`）、swap-file 轮转、空路径 stdin/stdout——均非 rtkrcv CLAS 回放主路径

**第二刀落地——输入读取/raw decode/epoch 合并基元（12-23）**：
- upstream `rtksvrthread` 输入段移植为同步基元：`read_inputs` 追加字节、镜像 log stream、维护 peek buffer；`process_inputs_once` 一次 drain+decode 三输入
- upstream `decoderaw` 首发车道：RTCM2/3 + receiver-native 分发（OEM3/4/SS2/CRES/JAVAD/BINEX/SBF）；`input_raw` 格式常量与共享 Raw facade 已补
- upstream `update_obs`：exsats/navsys 过滤、`rcv` 戳印、3xMAXOBSBUF epoch ring、`sortobs` time/rcv/sat 排序；`Obsd.rcv` 字段补齐
- upstream epoch 调度前排：`merged_epoch` 将 rover epoch 与最新 base epoch 合并到 2xMAXOBS 工作 buffer（rtkpos 消费形态）
- `update_eph` current/previous 替换逻辑+Nav facade 桥接；`strgettime` 与启动时 raw/rtcm 时间播种补齐
- fidelity 修正：MRTKLIB `MAXSAT=231`（含 LEO）与 `prcopt.exsats[231]`，替换骨架期 RTKLIB 旧值 221
- 明确延期：rtkpos/writesol 调度、CLAS/HAS/B2B/MADOCA correction routing、SP3/RNXCLK decodefile、UBX/DGS/QGC/STQ/NVS/RT17 独立输入状态合并

**第三刀落地——真实 server thread 输入闭环（12-23）**：
- Rust 所有权架构：start 后配置完成的 server object 移入 `Arc<Mutex<RtkSvr>>` worker，控制 facade 仅持 shutdown atomic/JoinHandle；无 C 式裸指针共享——live inspection 走 `with_worker` 锁保护快照，stop join 后 worker 终态搬回 facade
- server thread 每 cycle 自治执行 `process_inputs_once`：SBF 文件输入无需手工 pump 即填 obs ring、更新 nmsg、镜像 log stream
- upstream 线程退出语义：state=0 后线程自身关闭 8 路 stream、复位 nb/npb/nsb、释放 buff/pbuf/sbuf/obsdata；obs ring/nav/nmsg 保留供事后检查
- tick 初始化与 cputime 计数前排接线；周期性 command/NMEA/定位调度仍系后续层
- 结构修正：raw/rtcm decoder state 按 upstream 大对象纪律落 heap slice，start 控制 facade 不再构造 upstream 尺寸 decoder arrays；SBF `subfrm` 容量对齐 upstream 380 byte/satellite
- real-data blocker 证据：MALIB obsnav SBF 全文件 decode 仅持久化 QZSS 星历——GPS/GLO/GAL/BDS decoded-ephemeris block coverage 系真实定位闭环前排缺口

**第四刀落地——SBF 全星座 decoded-navigation blocks（12-23）**：
- upstream `decode_gpsnav/glonav/galnav/bdsnav` 移植并接线：GPSNav 5891、GLONav 4004、GALNav 4002、BDSNav 4081；QZSNav 4095 的 `adjust_WN10` 位拼接误差修正为 upstream 模运算语义
- raw navigation store 对齐 upstream：Eph 4 组（current/previous×I/NAV+F/NAV）、Geph current/previous、GLONASS frequency-channel 表；rtksvr `update_eph` raw-GLO 车道接通
- fidelity 修正：BDT week/tow 原先错用 GPS epoch——现按 upstream BDT0=2006-01-01，再加固定 14s 转 GPST；RTCM `adjgpsweek` 的当前时间改走 replay-adjusted `timeget`
- 真实数据证据：MALIB obsnav SBF 37MB 直通后 current set 持 GPS/GLO/GAL/QZS/BDS 星历（raw decoder nmsg：3660 obs、112 eph、24 GLO eph）——真实 SPP 闭环的数据 blocker 已解除
- 测试：672-byte real-frame fixture 覆盖五类 decoded block 的卫星编号、半长轴、week/tow、BDT 转换、GLONASS fcn 与重复播报抑制
- 明确延期：rover epoch→rtkpos/SPP→writesol 调度仍为下一开门

**第五刀落地——SPP/writesol 最小定位闭环（12-23）**：
- upstream `rtksvrthread` rover-epoch 调度前排移植：每个新 rover epoch merge 最新 base epoch→`rtkpos` 的 `PMODE_SINGLE` 分支→非空解 `timeset(sol.time+tt)`→`writesol`；upstream CPU-overload 计数行为按代码事实复现（计数但不 break）
- realtime SPP 桥接：receiver-native `Obsd`→`SppObs`，`sol`/SPP warm-start state 由 rtksvr 持有（upstream `rtk.sol` 的 Rust 所有权适配）；`outsol` 写两路 solution stream+peek buffer+nsol ring，启动时写 LLH header
- fidelity 修正连锁：PMODE_SINGLE 的 IFLC 改由 `ionoopt` 门控而非仅看 nf；`tropopt`/BRDC 门控接通；`[positioning].signals` 的 sigcfg 传入 raw decoder 并驱动 GPS/GLO/GAL/QZS per-band code selection；msm sigplan 补 Galileo row；SPP 上游测量权重/迭代细节同步收口（IFLC 3x 噪声、single-frequency ERR_CBIAS、OFF 模式先验方差、iteration-0 azel 清零/MIN_EL、QZSS 默认 slot1=L5、全 NX 收敛判据）
- real-data oracle：25,668-byte MALIB SBF compact fixture（nearest-to-epoch decoded nav blocks 前置+8 个真实 MeasEpoch，附合成 time-tag）在同输入/同信号选择下跑 upstream `mrtk run`（mode=single、sateph=brdc、iono=dual-freq、trop=off、correction=off）得 8 历元参考
- 历史对照：8/8 历元均 SOLQ_SINGLE 且 ns=14 与 upstream 全同；位置残差 max N 0.009m/E 0.019m/U 0.046m。该残余已由第二十八刀定罪为 GLONASS transmission-time clock correction 缺口并收口，不再是 realtime SPP 车道例外
- 测试：确定性 decode→position 车道 + 自治 server-thread 文件输入→stream3 solution file 车道；上游 oracle 容差门、信号选择槽位、输出头/行数/Q/ns 全绿
- 明确延期：null solution 1Hz、SOLF_STAT/outsolexs/monitor、base average、periodic command/NMEA、完整 rtkpos 多模式引擎

**第六刀落地——rtkrcv conf/toml 流配置闭环（12-23）**：
- upstream rtkrcv 双表加载语义移植：同一配置文件分别经 sysopts（处理/输出/文件选项）与 application-local rcvopts（server/stream/console/command-file 选项）加载；`RcvOptions` 保留 upstream 默认值，TOML/legacy conf 均走 legacy key 目标语义
- TOML stream/server 映射接通：`streams.input.*`/`streams.output.*`/`streams.log.*` 的 type/path/format、`server.cycle_ms/buffer_size`、console passwd/timetype/soltype/solflag、`files.cmd_file_*` 均有 Rust 存储目标；`start_with_config` 在 start 前排执行 `finalize+apply_obsdef`、NMEA lat/lon/deg→ECEF、correction format 8→SP3 兼容
- fidelity 修正：`positioning.systems` 的 SBAS/GLONASS bit 原先互错（SBAS=0x02/GLO=0x04）；mrtk-stream `STR_FTP/STR_HTTP` 常量由错误的 11/12 改 upstream 7/8，并补齐 full stream-type enum
- 验证：真实 TOML 文件→`load_config_file`→`start_with_config`→time-tagged MALIB SBF replay→stream3 solution file；8/8 历元 ns=14、Q=5，upstream oracle 对照 max N 0.009m/E 0.019m/U 0.046m；原 positioning 测试 oracle 门同步收紧到该 cm 级事实
- 明确延期：全局 stream timeout/reconnect/swap options、solution output 的 SOLF_XYZ/ENU/stat 与 extended NMEA、command-file readcmd/periodic command、console/monitor/antenna/DCB/geoid 辅助文件、save/restart 修改语义

**第七刀落地——realtime SPP covariance/time 输出 fidelity（12-23）**：
- `mrtk-spp` LSQ inverse normal matrix 按 upstream `sol->qr` 顺序传出（xx/yy/zz/xy/yz/zx）；rtksvr `Sol.qr` 不再置零
- `outsol` 移植 `soltocov+covenu`：ECEF covariance 旋转到 ENU，sdn/sde/sdu 与 signed sdne/sdeu/sdun 按 upstream `SQRT/sqvar` 语义输出；`timeu=3` 与进位规则修正（原先错误打印 6 位小数）
- upstream `estpos` 解时刻修正接通：realtime `sol.time=obs.time-dtr/CLIGHT`（`SppSolution.dtr` 仍为 metre 供 post/PPP solver seed 车道使用）
- oracle 证据：MALIB 8/8 历元 timestamp 与 upstream 逐字符串一致；当时 covariance 前 7 历元全部字段显示精度逐位一致，epoch7 仅 `sdn` 末位差 0.0001，位置残差仍 max N 0.009m/E 0.019m/U 0.046m。第二十八刀补齐 upstream `sol_t::qr` float 量子化后该 covariance 末位差也消失，完整 solution fields 已逐 token 一致
- 当时明确延期：post lanes 尚未把 `SppSolution.qr` 写入 post `Sol`；velocity covariance/outvel、geoid height、post lanes 的 SOLF_XYZ/ENU/NMEA/stat 仍后续。后续状态校正：post `qr`、XYZ/ENU/NMEA dispatch、geoid height 与 outvel formatting/SPP Doppler wiring已闭合；SOLF_STAT仍未闭合

**第八刀落地——CLAS 改正流到达消费（12-23）**：
- `decoderaw` 接入 raw `STRFMT_CLAS` 车道：inpstr2(index1)→CLAS ch1、inpstr3(index2)→ch0 的 upstream 反向映射按代码事实复现；`rtksvrstart` 仅在 `PMODE_PPP_RTK` 且存在 CLAS 输入时分配两通道 decode state
- rover time 作为 GPS week reference 输入 CSSR byte-stream machine；orbit/clock/bias/trop bank 随字节到达即时持久化，无需 post 式整文件预加载
- upstream 60s rate-limit 移植：已解码 L6 时刻领先 rover time 超过 60s 时停止消费，未处理字节 memmove 保留在输入 buffer 头部，防止 bank ring 覆盖定位仍需要的 young corrections
- 测试证据：2019239Q 首 5 个 L6 frames 直通后 ST1/2/3/4/11 均 decode，orbit/clock/bias/trop bank 均非空、L6 epoch=1566921600、输入清零；第二条 lane 验证 100s 超前输入整段保留且 byte-for-byte 不丢
- fidelity 例外在案：upstream `decode_qzs_msg` 仅在 sync=0 时返回 10；Rust dispatch 目前不暴露 sync bit，rtksvr SSR counter 以 ST10/ST11 message completion 近似——counter 诊断语义，不影响 bank 内容
- 明确延期：container stream L6 redirection（UBX/SEPT/DGS/QGC）、grid-definition 载入与 network selection、`bank_get_close/update_global/check_grid_status`、2ch merge、PppRtkPipeline 定位闭环

**第九刀落地——CLAS realtime snapshot/update_global 前排（12-23）**：
- `bank_get_close_realtime` 从 post harness 的 vintage-shift 实验中分离：realtime/rtksvr 按 upstream 用未平移 orbit epoch 做 trop/pbias/clock temporal chain；post harness 的 `NO_VINTAGE/TROP_SHIFT` 环境门行为保持不动
- upstream bootstrap scan 接线：ST10/ST11 correction-epoch completion 后扫描 network1..31，所有可用 snapshot 的 orbit/clock/bias 经 `clas_update_global` 写入 rtksvr 持有的 `nav_ssr_ch[2][MAXSAT]`/`clas_facility`
- fidelity 修正：mrtk-clas `MAXCODE` 从 RTKLIB 旧值 68 改 MRTKLIB 70；`Ssr` 映射保留 signal-mode→nav code slot 语义（corr slot 与 nav slot 不混同）
- 测试证据：2019239Q 首 5 frames 后 network2 realtime snapshot gridnum=11、STEC 110、valid ZWD 11；channel0 14 颗卫星 orbit/clock 更新、13 颗 bias 更新，sat14 deph=(-0.3104,+0.6976,+0.3968)、dclk=-0.1536、pbias slot0=-6.189 精确断言
- 明确延期：fastfix per-network 状态迁移、`clas_check_grid_status`、grid-definition 载入/network selection/local current snapshot、bias base composition upstream-oracle  adjudication、container L6 redirection、PppRtkPipeline 定位闭环

**第十刀落地——CLAS grid definition/status/network selection（12-23）**：
- `BankCtrl.fastfix[CLAS_MAX_NETWORK]` 从硬编码初始 true 升为 upstream 动态状态；`clas_check_grid_status` 在 realtime snapshot scan 中按 orbit+trop 存在、ZWD valid、STEC>=8 更新 per-network grid status，并按 trop epoch 结束 fastfix 初始窗口
- `file-cssrgridfile`/`files.cssr_grid` 配置在 rtkrcv post-start auxiliary lane 载入；upstream 是共享 grid table，Rust 因 channel ownership 每 channel 复制同一 `GridPos`（语义等价，结构差异登记）
- `clas_get_grid_index` wrapper 落地：双 channel candidate scan、nearest/rectangular 3-4 point selection、inverse-distance/barycentric weight、bilinear Gmat/Emat、network sticky
- 测试证据：2019239Q 首 70 frames（L6 time 1566921665）后 net7 valid grids=22、net8=20、net2=11；MALIB pos(36.068749578,140.128344322) 选 network7 index[16,17,19,20]、weights[0.3870533771,0.2722097267,0.1787594671,0.1619774291]；北移到(37,140) 仍 sticky network7
- 测试 caveat：该 selection fixture 为单 shot 解码把 rover reference 前移以避开 60s rate-limit；rate-limit 本身由独立测试覆盖。真实多流 pacing/到达同步仍是后续 server-thread lane
- 明确延期：grid selection 尚未接入 rover-epoch PppRtk positioning；current/backup correction snapshot、`check_grid_status_time`、local trop/STEC interpolation、ocean loading、container L6 demux 未闭环

**第十一刀落地——CLAS current/backup epoch snapshot 前排（12-23）**：
- upstream `clas_get_correct_fac` 与 `check_cssr_changed_facility` 落地：L6 msgid vendor/pattern bits 映射 correction facility；facility 变化清空 orbit/clock/bias/trop rings 并重置 bank control/fastfix
- `ChannelState.current/backup/backup_grid` 落地；`clas_backup_valid/backup_current/restore_backup` 单 channel（l6mrg=0）语义含 180s freshness、facility match、backup clock re-anchor
- `prepare_clas_correction` 复现 `clas_ssr2osr` 前排：rover 位置 grid selection → obs-time network snapshot → L6-time fallback → backup gap bridge → `clas_update_global`
- 测试证据：首 70 frames 后 rover epoch t=1566921665 network7 snapshot gridnum=22、orbit=1566921660、clock=1566921665、trop=1566921645、facility=0；人为清空 gridstat 后 backup bridge 仍恢复 network7/clock1665，backup invalidated 后正确失败
- upstream `clas_update_local` 本身仍系 Phase-4 placeholder/no-op；本地 trop/STEC measurement interpolation 不属于该函数而系后续 zdres/corrmeas lane
- 明确延期：`prepare_clas_correction` 尚未接入 `process_positioning` 自动调度；measurement correction assembly、satposs SSRAPC、PppRtkEngine epoch、2ch merge、ocean loading、container L6 demux 未闭环

**realtime NMEA primary output prerequisite（12-24——task71 oracle 前件落地）**：
- upstream `outnmea_rmc/outnmea_gga` 移植到 `mrtk-post`：UTC rollover、deg2dms carry、RMC mode/velocity-direction memory、GGA quality inverse mapping、embedded geoid height、checksum/CRLF 与 `SOLQ_NONE` empty sentences 均按 upstream；direct C probe oracle 的 valid/empty 四句子字符串级一致
- rtksvr `writesol` 现按 per-stream `SolOpt.posf` 分发：NMEA stream 输出 RMC+GGA 主句并 suppress header，LLH stream 守恒；`nmeaintv[0]`/`maxsolstd`/`clasrefid` 主路径接通；PPP-RTK successful solution 从 current correction channel(s) 编码 `sol.refid`
- 验证：rtksvr seam red-green 证明实现前 NMEA stream 仍输出 LLH、落地后两主句与 upstream direct oracle byte-identical；aligned raw replay regression 守恒
- boundary：SOLF_STAT、monitor、XYZ/ENU、postprocessing NMEA writer 与 external geoid-file wiring 仍未落地；extended `outsolexs` GSA/GSV 已由 task93 收口（见 P3 第2项）；本刀只为 2ch upstream NMEA oracle 提供 primary sentence substrate
- 剩余队列中的 “NMEA” 此后特指 stat/output management 面，不再包含 RMC/GGA primary 与 extended GSA/GSV lanes


**full-hour official 2ch matrix（12-24——task78 落地）**：
- upstream baseline 已按 CMake/CTest 重建：line-count gate 为 3240/3600，nsat gate 为两 lane fixed epochs 各至少 1000 且 merge mean-single mean≥0.5，merge absolute gate 为 GSI-F5 `960627.25.pos`（2025/06/06、0.120m tolerance、90% fix、30m max-error）。upstream commit `62f07aa` 的 6/6 PASS（含 fixture setup/cleanup，四项 official matrix 全过）baseline、hash、runtime 与压缩输出入库在 `crates/mrtk-rtksvr/tests/data/clas2ch_full/upstream_matrix_oracle.txt`
- Rust harness `golden_rtksvr_clas2ch_full_utest.rs` 已入库：full-hour rover/L6/F5 fixture，ignored release test 用 separate child processes 并行跑 single/merge lanes（`timeget/timeset` 是 process-global/non-reentrant），复现 upstream official aggregate gates；不是 clipped 120s oracle，也不要求 exact NMEA line equality（upstream 自身注明 realtime repeated runs 有 scatter）
- Rust execution PASS（375.12s）：single/merge 各 3594 GGA rows、3547 fixed epochs，fixed mean nsat `14.621934028756696`/`15.56752184945024`、delta `0.9455878206935431` 均与 captured upstream baseline 一致；merge absolute gates p68 6.332cm、p95 7.174cm、fix 98.69%、max 5.183m 全 PASS。执行证据在 `rust_matrix_execution_2026-12-24.txt`
- direct comparison：merge 3594/3594 `(quality,nsat)` pairs exact；single quality exact、早期 float 仅 3 个 nsat difference；single 3543/3594、merge 3129/3594 GGA lines byte-identical，坐标残余系 upstream documented realtime scatter level（merge max 约 14.4mm horizontal/9mm vertical）。本任务只建矩阵，不做引擎语义修复；full matrix 因成本/release 要求继续 `#[ignore]`

**full-hour official rt_clas_sf1gap matrix（12-24——task84 落地）**：
- upstream fixture/gate semantics 已移植：`make_clas_sf1_gap.py` 的 ST1 bit extraction、每 300s 触发、五连续 250-byte frames 原地清零、`.tag` 原样复制；`check_clas_sf1_gap.py` 的 GPST=UTC+18 keying、missing-as-Single、`t-1` Fixed 才评估、70s window、T+30 后 refix gate 均在 `golden_rtksvr_clas_sf1gap_utest.rs`
- upstream baseline 入库：commit `62f07aa` 5/5 PASS，rtkrcv lane 131.79s；输出 3594 GGA，`T=60300/60600/60900` 三事件均 0 single+missing 且 refix；压缩 oracle 与详细 hash 在 `crates/mrtk-rtksvr/tests/data/clas239_full/sf1gap_upstream_matrix_oracle.txt`
- Rust execution PASS in 135.12s：生成 fixture hash 与 upstream-style artifact 完全一致，输出 3594 rows/quality-keyed epochs，official line gate 2700 与 recovery gate 全过；执行证据在 `crates/mrtk-rtksvr/tests/data/clas239_full/sf1gap_matrix_execution_2026-12-24.txt`
- direct comparison：RMC+GGA keyed rows 7188/7188 全覆盖，RMC speed 3594/3594 exact；quality 3557/3594、nsat 3563/3594、correction age 3564/3594 exact；164205 后三项均 1076/1076 exact。残余集中在 `::+2400` catch-up transition（164130-164207），不是本矩阵定罪对象
- boundary：本项是 integration-matrix 广度，不声称 correction-input scheduler parity；official gates 比较仅限 RMC/GGA primary output（extended GSA/GSV 已由 task93 落地但未纳入 official gates）；release x10 成本下继续 `#[ignore]`

**realtime 2ch union row ordering（12-24——task77 落地）**：
- upstream merge-mode `ddres` 按 raw rover observation array 顺序扫描 reference/member；两个 channel 的 zdres residual 以同一 raw index 寻址，correction 缺失只是 invalid zero row。solution `ns` scan 只计数、顺序不影响数量，但 reference tie、member row permutation 与 filter arithmetic 都依赖 raw ordering
- `MultiChannelInput` 现在显式携带 `rover_order`；production 从已按 upstream `sortobs`（time/rcv/sat）排序的 `meas_obs` 传入 raw rover order，prefit/SND/TRD exact postfix 全部贯通。union scan 先按 raw order 过滤出任一 channel assembled satellite，再仅对 malformed incomplete ordering 做 defensive append fallback；`inp.obs` union 同样按 raw order 组建
- red-green：ordering seam 先 compile-red；equal-elevation tie regression 固定 raw `[1,2,3]` 选 sat3 而非 append `[1,3,2]` 选 sat2，member-row regression 固定 raw `[2,3,4]` 而非 append `[3,4,2]`。真实 120s 2ch oracle 与 aligned raw replay 守恒
- boundary：full-hour matrix 已由 task78 收口；synthetic oracle 直接证明 ordering seam，clipped real-data oracle 是守恒证据而非 natural tie oracle

**realtime per-channel pbslip persistent lifecycle（12-24——task76 落地）**：
- upstream `pbslip[ch]` 是 epoch-local 工作数组；跨历元状态是 per-channel `prtk_ctx.cpc/pt0`。reference correction 汇总两通道、member correction 只消费选中 channel，MAXREF retry 重新组建工作数组
- Rust channel-owned `PbiasCont` 现在随 `ReasmSat` 进入 SND/TRD reassembly；first-pass 捕获 generation time/orb-clock pair/valid slots/filreset suppression，postfit 用重算后的 compensation/CPC 写回 continuity key。selfreqpair 只控制 residual rows，不再跳过 inactive secondary slot 的 correction/CPC continuity；assembly 消费 configured `nf` 并按 upstream `nf*2` compact residual layout 写 code rows，而非 hardcoded NFREQ。one-shot repair、120s correction-age window、per-channel independence 与 facility suppression regression 守恒
- red-green seam 证明 pbreset 移除 compL 时 persistent continuity key 更新为 postfit recomputed CPC；POSL1 secondary-slot regression 先证 inactive `cpc[1]==0` 后修复，aligned replay 红绿固定 residual-row exclusion 与 continuity commit 的拆分。真实 120s 2ch oracle 与 aligned raw replay 守恒（clipped windows 未自然触发 repair，仅为 conservation evidence）
- boundary：antenna/windup 等其他 position-dependent correction terms 仍非完整 zdres 重算；upstream MAXREF `cpc_/pt0_` transaction rollback 的罕见 edge（postfit commit 后 retry 在 postfit 前失败）尚未逐字建模且无 oracle evidence；union row ordering 与 full-hour matrix 已由 task77/78 收口

**realtime CLAS phase-discontinuity lifecycle（12-24——task75 落地）**：
- CLAS bias bank 现在按 upstream `set_cssr_bank_pbias` 把 2-bit discontinuity counter 加 valid bit 后按作用域打包：network/ST6 写 shift0，global/ST5 写 shift4；base+delta composition 继续 OR 两套 indicator，outdated golden expectation 已修正为 upstream packed form
- rtksvr 在 correction retrieval/update_global/update_local 后、zdres assembly 前执行 `detslp_discnt`：扫描 rover observation×frequency×channel，按 current correction smode+expanded SSR phase bias 解析 bias signal，使用 `nav_ssr_ch[ch]` 的 packed counter 更新 engine persistent `discnt[ch][sat][f]`；任一 channel counter advance 都 OR 成一次 reset，同时仍继续 consume 其他 channel 的 indicator
- counter transition 且 raw phase+code+wavelength 有效时调用 upstream `set_init_pb`（raw rover observations、common-bias offset、covariance isolation、`-minlock`、`pbreset`）；measurement 缺失时按 upstream 清 x/lock，不置 `pbreset`；两种路径均置 slip bit
- red-green：bank packing unit 先证 raw 2 vs packed global 96；rtksvr seam 先 compile-red，随后覆盖 first-valid initialization、counter transition reset、measurement-missing clear、per-channel persistent memory；base-composition OR regression 固定 network+global bit union
- conservation：真实 120s 2ch oracle x2 与 aligned raw replay regression 均通过；这些 clipped fixtures 是守恒证据，未单独证明 natural discontinuity-transition oracle
- boundary：full-hour matrix 已由 task78 收口；`discnt` 生命周期按 Rust server/filter engine scope 持有，而不是 upstream process-static `prtk_ctx` 跨 server restart 生命周期；per-channel `pbslip` lifecycle 与 union row ordering 已由 task76/77 收口

**realtime pbreset nonlinear reassembly compensation（12-24——task74 落地）**：
- SND/TRD reassembly callback 接收当前 `ssat.slip/pbreset`；`ReasmSat` 保存 first-pass compL 与 CSSR/meas compensation inputs，reassembly 重新执行 compensatedisp 并按 `comp_new-comp_first` 调整 CPC
- CSSR lane 的 pbreset coefficient zeroing 持久写回；meas lane 按 upstream 跳过当次 GF compensation。compensation state 改为 correction-channel-owned，对齐 upstream `comp_*[ch]`
- direct seam 覆盖 CSSR persistent zero、meas skip、channel ownership；engine MAXREF seam 证明 callback 收到 transient pbreset。120s 2ch oracle 与 aligned raw replay 守恒
- boundary：antenna/windup 等其他 position-dependent correction terms 仍非完整 zdres 重算；full-hour matrix 已由 task78 收口；`pbslip` persistent lifecycle 与 union row ordering 已由后续刀收口

**realtime 2ch OR retrieval/shared-grid lifecycle（12-24——task73 第二小步落地）**：
- upstream multi-channel correction-fetch prologue 已改为单次编排：shared grid selection、per-channel bank lookup fallback、merge silent-source skip、OR semantics、all-fresh-failure backup bridge、backup-current-before-clear 与 failed-channel `clear_current`
- shared-grid ownership 已纠正：positioning 两通道消费 upstream `grid[0]`；decoder-owned channel1 grid 不被 overwrite。`backup_current` 把 shared grid 写入 per-channel `backup_grid`，restore 只写回 grid[0]
- 真实 fixture red-green seam 覆盖 silent skip、bank failure OR、stale-snapshot backup copy-before-clear、all-channel backup restore/invalid clear；120s 2ch oracle 与 aligned raw replay 守恒
- 当时 boundary（pbreset nonlinear reassembly 与 multi-channel phase-discontinuity 已由后续刀收口）：`pbslip` age/persistent lifecycle、union ordering、full-hour matrix 仍未完成

**realtime 2ch facility lifecycle（12-24——task73 第一小步落地）**：
- `clas_lastfac[2]`/`clas_filreset` 已落地为 server/filter-lifecycle scoped state；live current correction 才更新 facility memory，missing current 既不更新也不清除
- `check_same_fac` 的 missing-current fallback 已按 upstream 实现，correction gap 不再因 zeroed current facility 被误判为 facility change
- facility reset 在下一 rover epoch `udstate` 前消费：static 保留 position、清零后续状态，dynamics 清零全部 x；covariance 仍由 upstream x==0 initialization paths 重建
- 守恒：真实 120s 2ch oracle 与 aligned raw replay regression 通过；full workspace 154 suites/462 tests 绿
- 当时 boundary（OR retrieval/shared-grid writeback 已由下一小步收口）；本步仍无 different-facility real-data oracle

**realtime 2ch use_ch phase-bias lifecycle（12-24——task71 第四刀落地）**：
- `pch` 误判平反：upstream `clas_osr_zdres` 对每个进入 assembly 的卫星无论单行频率是否有效都分别给 phase/code 增加 `nf`，因此 `nvtmp=2*nf*assembled_satellites`；两通道 `nf` 相同，Rust 比较 assembled satellite counts 就是 exact upstream priority comparison，不再是 approximation
- `use_ch/refsat2` 已升为 engine persistent state，并随 upstream 在每次 merge-mode ddres（含 SND validation、TRD fixed validation、失败的 MAXREF attempt）改写；`use_ch` 每轮重置为 -1，`refsat2` 未找到新 reference 时保留旧值。upstream static context 的首轮 zero-initialized `pre_use_ch` quirk 也逐位保留：第一轮 channel0 member 不触发 reset
- different-facility FST pass 的 channel switch/new-reference rule 已接 upstream `set_init_pb`：member channel 改变或 reference change 后新 reference 的上一轮 channel 与当前 row channel 不一致时，用 raw rover phase-code 重新初始化 phase bias，写回 covariance isolation、`-minlock` 与 `pbreset`；实现保留 upstream 的 `xp` residual copy vs `rtk->x/P` persistent state ownership split，reset 不回头污染本轮已形成的 residual，但会成为 filter2 初始状态并在 MAXREF failure 后继续存活
- rtksvr 不再用 correction-assembled/ISB-adjusted rows 覆写 `EpochInput.bias_obs`；`udbias/udion/set_init_pb` 共享 upstream raw rover measurements 语义
- red-green：`merge_channel_switch_reinitializes_phase_bias` 先证 priority channel 0→1 后 `pbreset` 仍 false，落地后通过；真实 120s merge oracle x2 守恒（该 fixture same-facility，因此它是 conservation evidence，不是 different-facility reset 的 real-data oracle）
- 当时 boundary（pbreset nonlinear reassembly 与 multi-channel phase-discontinuity 已由后续刀收口）：per-channel `pbslip` correction-age/persistent lifecycle、union row ordering 与 full-hour official 2ch matrix 仍未完成；本刀没有不同 facility 的 real-data oracle

**realtime 2ch measurement-merge epoch wiring（12-24——task71 第三刀落地）**：
- `MergeEpochInput`/multi-channel engine lane 已接入 rtksvr：两路 correction-owned zdres observations、per-channel trop map、same-facility flag、multi-channel nonlinear reassembly、MAXREF retry、postfit/fixed-state validation 与 formed-`vsat` restoration 贯通；merge active 时 rover union observations 只用于 upstream solution satellite scan
- 真实 120s oracle 已收口：80/80 fixed epochs 的 refid 全为 upstream merge `0243`，fixed-nsat sequence 与入库 upstream merge oracle完全一致；clean upstream x2 control 与入库 x10 oracle 的 114-row GGA/fixed-nsat sequence 完全一致，因此 Rust regression 改走 x2 pacing，避免 debug-build 下 x10 wall-clock throughput artifact
- 决定性根因链已定罪并落地：BINEX decoder 不再错误 suppress QZSS L5；`clas_osr_selfreqpair` 按 raw slot/posopt 动态选择 frequency pair；CLAS bias/trop freshness 对齐 upstream 120s；ddres phase-row validity/formed-residual `vsat` 语义修正；`adjust_r_dts` 改用 plain `ephpos/eph2pos` 的 analytic relativistic broadcast clock，而非 SSR finite-difference clock（最后的 ns16-vs-ns15 根因）
- 数值基元随本刀固化：PPP-RTK dense filter/`matinv` 与 fixed covariance transform 可走 upstream 相同 LP64 LAPACK/BLAS ordering，holdamb constraint ordering 对齐 upstream system-outer/frequency-inner；这些是 upstream numerical-layout fidelity substrate，不单独宣称解释 merge 改善
- 当时 boundary：`pch` exact-count 与 `use_ch` switch reset 已由第四刀收口/平反；multi-channel phase-discontinuity（task75 已收口）与 backup age lifecycle 当时仍未完整；第三刀证明 clipped real-data merge discriminator，未完成 upstream full-hour 2ch/merge_abs/nsat official matrix

**realtime 2ch ddres merge primitive（12-24——task71 第二刀落地）**：
- `ddres_multi_channel` primitive 已落地并以五个 synthetic oracle 固定 upstream 语义：priority fallback、single-channel reference restriction、shared later-channel geometry overwrite、balanced alternation、common-reference 双通道 freshness
- 当时边界：尚未接入 engine/rtksvr epoch flow；multi-channel `EpochInput`/same-facility/reassembly 与 120s fixed-nsat oracle 已由第三刀收口，`pch` exact counts/`use_ch` phase-bias reset 已由第四刀收口

**realtime 2ch correction-channel substrate（12-24——task71 第一刀落地）**：
- upstream 前120s 2ch fixture/oracle 入库：merge/single 均 114 rows/80 fixed，merge fixed refid 全 `0243`、single 全 `0203`，mean fixed nsat `14.6125` vs `13.725`
- `MeasAssembler` channel-local SIS/`cpc`/`pt0`/facility suppression 与 rtksvr per-channel correction substrate 已落地（prepare/snapshot 后续由 task73 改为 upstream shared-grid OR retrieval）；realtime regression red-green 证明 merge fixed epochs 从 `0203` 变为 upstream `0243`
- 当时边界：filter 仍只消费第一个 assembled channel；ddres merge selection/priority/shared geometry/fixed-nsat discriminator 已由第三刀收口，per-channel `pbslip` persistent lifecycle 仍在案

**P2 MADOCA positioning consumption 勘察定案（12-23 task55）**：
- upstream chain：`rtkpos` 先 SPP seed；`mode>=PMODE_PPP_KINEMA` 用 fresh `sol.rr` 先 `miono_get_corr`，再 `pppos`；每历元后 `sol.qr→prev_qr`。完整 consumption = generic `satpos_ssr` + MADOCA SSR bias `corr_meas` + `const_iono_corr` 三段
- Rust 缺口：`const_iono_corr` 未移植；`ppp_epoch` 无 nav/pppiono/prev_qr seam；generic `satpos_ssr`/`mcssr_sel_biascode`/SSR `corr_meas` 未移植；rtksvr 无 persistent `Ppp` engine，且非 PPP-RTK mode 目前静默落 SPP；receiver realtime code index 到 PPP RINEX packed code 的 sigplan-aware conversion 未建
- 下一刀最小 red-green：`mrtk-ppp` 的 `const_iono_corr` core + prefit integration。upstream extern 可用 direct synthetic probe 精确比对 nv/v/H/var/bsys 与 gates；`ionocorr=off` 车道不变
- 后续次序：generic SSR positioning primitives → realtime PMODE_PPP shell/conversion/prev_qr → SBF L6D+L6E MADOCA PPP-AR/IONO end-to-end；LG290P float oracle 另需 IFLC PPP combination，不作为第一 realtime oracle

**P2 第四十一刀状态（12-24 realtime PMODE_PPP persistent shell 落地）**：
- upstream `rtkpos` PPP branch 最小闭环接通：SPP seed/outsingle suppression/`miono_get_corr`/`satposs_ssr`/persistent `Ppp`/`update_stat` writeback；`rtksvrstart` mode6-8 reset ownership 与 `PrcOpt→PppOptions` production mapping 已落地
- synthetic red-green regression 覆盖 start allocation、SOLQ_NONE suppression vs outsingle fallback、valid-zero SSR 八历元 covariance tightening、process_positioning routing；aligned replay 守恒
- LG290P upstream-oracle replay：Rust 584/584 PPP epochs 有输出，首 PPP 时刻与 ns30 jump 对齐；全窗数值尚非 parity（31/584 `(Q,ns)` mismatch、max3d 0.929864m 集中在收敛段），steady tail 约 cm 级（N/E 1-2cm、U 3cm）。该差距已登记为下一刀数值收口对象
- 剩余：收敛路径 usable-satellite/ephemeris-selection parity、ns dropout、official IFLC lane、`udbiass` product-file hookup、static/fixed dynamics modes

**P2 第四十二刀状态（12-24 realtime PPP usable-satellite/slip fidelity 落地）**：
- `rtksvrinit` empty ephemeris sentinel 对齐 upstream：`eph iode/iodc=-1`、`geph iode=-1`；`update_ssr` 不再让 empty previous slot 错误验证 zero-IODE MADOCA orbit。真实 LG290P 定罪链：sat80 在 broadcast iode122 到达前先收 zero-IODE orbit，Rust 原先进 copy 后丢失 sat80 30s；upstream 保留 iode121 correction/previous ephemeris 桥接
- `thresslip` realtime mapping 修复（LG290P 配置 0.15m，替代原 hard-coded 0.05m）、LLI `&3` upstream semantics、MADOCA/HAS SSR phase-bias discontinuity detector（限 SSR APC/COM ephemeris mode）与 persistent `ssat.discont` 落地；追加刀已删除非 upstream GF rate-learning，恢复 fixed per-frequency threshold semantics
- oracle 改善：LG290P common 584/584；`(Q,ns)` mismatch 31→1，sat80 `06:21:33-06:22:03` dropout 消除；max3d 0.640200m/mean3d 0.164318m。剩余 `06:23:34` 一历元差为 G07 elevation≈10° mask boundary 的数值 parity 问题，转入 convergence/covariance 收口
- 剩余：`detslp_dop/detslp_code`/`pt-ph` state、收敛路径 covariance display parity、official IFLC lane、`udbiass` hookup、static/fixed dynamics modes

**P2 第五十九刀状态（12-24 realtime PPP SPP valid-single/udclk ownership fidelity 落地）**：
- `SppSolution` 公开 input-order `vsat`，RAIM retry solution-level azel/vsat 映射回原始行；realtime/post/pppseries drivers 按 upstream `pntpos` 每历元清空并重写 `ssat.vs/azel`，`ppp_res` 在 residual formation 前排除 `vs=0` satellite
- prefit-rejected carrier 不再标记 `ssat.vsat`；`udclk` 恢复 upstream second-scale `sol.dtr` conversion roundtrip，保留 oracle ulp arithmetic
- upstream x2 原输出被证非 canonical：fresh upstream x2 repeat 前 284 行与 upstream x1 逐 token exact。Rust x2 validation 285/285 rows `(Q,ns)` exact、mean3d `0.0011285m`、max3d `0.0039151m`，但与落地前输出 0 行差异；本刀为结构 fidelity，mm 级 residual 继续 task68

**P2 第五十四刀状态（12-24 realtime PPP udbias frequency-ratio arithmetic fidelity 落地）**：
- upstream 未缩放实际频率比与 `SQR` multiplication grouping 已落地；BDS direct C oracle f0/f1 bias bit pattern exact
- negative evidence：epoch33 matrix prefit `v` maxdiff 仍 `5.48e-7m`，说明该 ulp 源必要非充分；下一刀定罪 SPP seed measurement-chain bit parity（satposs/prange/varerr/H-v 输入）

**P2 第五十三刀状态（12-24 realtime SPP upstream LAPACK lsq fidelity 落地）**：
- `mrtk-core::lapack` 集中移植 upstream `matmul/matinv/lsq`；direct upstream C oracle 的 x/Q bitwise exact。SPP seed 现在保留 upstream `H[k+j*NX]` 转置布局、逐行 sigma-standardize 后走同一 LAPACK sequence
- epoch33/internal ep28 matrix evidence：prior position 差 `0.5–1.4e-9m`、H maxdiff `2.7e-15`、R maxdiff `2.1e-14`；prefit v 残余 `1e-8–5.4e-7m` 呈 satellite/state 相关，下一刀定罪 bias/iono temporal initialization arithmetic/rounding order
- x1 partial replay 首27共同历元 mean3d `0.000223m`（此前同窗 `0.000282m`），首11行完整 display exact；不作为完整 parity oracle

**P2 第五十二刀状态（12-24 realtime PPP bias lifecycle/update_stat/LAPACK filtering fidelity 落地）**：
- `maxout=5` outage-expiry prepass、observation-code/MW slip、slip 后 valid-bias rewrite、per-pass `vsat` 清空+成功历元 `update_stat`、zero-ssat-elevation 5° clamp 均按 upstream 落地
- upstream exact-input matrix replay 证明 Rust LAPACK FFI posterior bitwise exact、native filter 在半毫米级分歧；`lapack-ffi` 已默认启用并无条件使用，CI 安装 LAPACK/BLAS。epoch33 live H/R/prior-P 已 bitwise exact
- 新定罪：残留 x/v `1e-9–1e-6m` 的源头首先是 kinematic PPP 每历元重置所消费的 SPP seed LSQ arithmetic；下一刀做 upstream LAPACK `lsq` fidelity，不做 symptomatic covariance 调整

**P2 第五十刀状态（12-24 realtime PPP udiono expiry/reinit ordering fidelity 落地）**：
- upstream 先独立 expire `outc>GAP_RESION` 的 iono state、再扫描当前历元；Rust 已在同历元重建。真实 G07 `outc=121` red-green 归零不重建→重建 `-0.7558608845919175m`
- LG290P x2 oracle `(Q,ns)` mismatch `1→0`、584/584 exact；mean3d `0.001994m`、max3d `0.011788m`、tail10 `0.001524m`。位置差已落入 upstream x2 自重复噪声包络；covariance display 与 `06:23:06–19` 小 transient 继续收口

**P2 第四十九刀状态（12-24 realtime PPP maxinno disable-gate fidelity 落地）**：
- upstream prefit gate 的 `maxinno>0` 前提已补；`maxinno=0` 现在按 upstream 禁用 innovation rejection。synthetic 100m code-innovation red-green `nv=0/exc=true→nv=4/exc=false`
- LG290P oracle innovation=50，本刀为结构 fidelity 清理，不改变当前 oracle lane

**P2 第四十八刀状态（12-24 realtime PPP phase-windup sun-frame fidelity 落地）**：
- upstream `sat_yaw` 使用 ECEF `sunmoonpos`，Rust 原误用 ECI intermediate vector；direct upstream probe oracle `-0.078605147970965cy` 下 Rust `+0.455369151446931cy→<1e-12cy`
- LG290P `06:20:26` 首个30卫星 epoch 的120条 prefit residual/state decomposition 已与 upstream 显示精度全一致，measurement/model 初始化链闭合；剩余 `06:22:26–42` transient 转查 temporal update/correction-arrival scheduling
- x10 replay 的5s ST3 correction-boundary catch-up 受 server-cycle/tick-burst 相位影响，属于已登记 wall-clock scheduling artifact 候选；upstream/Rust x2 aligned oracle 用于分离，不用单次 x10 transient 直接判滤波器罪

**P2 第四十七刀状态（12-24 realtime BDS generation/clock-state fidelity 落地）**：
- C07/C08 在 LG290P 配置中是 BDS-3，Rust PPP 原硬编码 PRN≤18 为 BDS-2 并误用零值 BDS2 clock state；改为 upstream `is_bds2prn` 配置语义后，`06:20:26` C07/C08 prefit 残差从约14.3m 偏差收至厘米级/毫秒级 display parity
- `start_with_config`/`postpos` 现在应用 `bds2prn`；SPP receiver-clock column 同样区分 configured BDS2。red-green 覆盖 C07 默认 BDS3、C09/C10 configured BDS2
- LG290P 584/584：mean3d `0.027660m`、max3d `0.131835m`、tail10 mean `0.013570m`；covariance mean/max abs diff `0.000129/0.001700m`，前26历元22个六项 display fields 逐位一致。剩余 `06:22:26–42` 垂直 transient 与 G07 elevation boundary 继续 task68

**P2 第四十六刀状态（12-24 realtime PPP process-noise interval fidelity 落地）**：
- `ppp.tt/prev_time` 现在在 `ppp_epoch` 入口（含 early insufficient-satellite return 前）按当前历元更新，匹配 upstream `rtkpos` 在 SPP seed 后、`pppos` 前设置 `rtk->tt` 的顺序；不再把第二历元 temporal update 错按 `tt=0`
- deterministic synthetic red-green：旧顺序下 `dt=0/1s` 第二历元 covariance 不可区分；落地后 trop/iono covariance 严格增大
- LG290P 584/584：`06:20:17–06:20:25` 六项 covariance display fields 连续 10 历元与 upstream 逐位一致；`(Q,ns)` 仍仅 1 个 G07 elevation-boundary mismatch，mean3d `0.141583m`、tail10 mean `0.035947m`。ns6→30 后 cross-covariance sign/magnitude 继续收口

**P2 第四十五刀状态（12-24 realtime MADOCA URA/variance fidelity 落地）**：
- ST7 URA bit-width 从 Rust 3bit 修为 upstream 6bit；live upstream trace R07=`0x1A`，synthetic red-green C09 `0x07→0x1A`。该 bug 既截断 URA 也错位后续 compact-CSSR bit cursor
- realtime PPP measurement variance 现在贯通 `satposs_ssr.var → var_rs → opt.uraratio*var_rs`；R07 phase sigma direct oracle el13.2°/68° 与 upstream `0.0258/0.0173m` 在 `2e-8m` 内一致。postprocessing precise lane 显式传 `vare+varc`，但 SP3 std parsing 仍多为 0，后续另行收口
- LG290P controlled early-window（168 epochs）max3d `0.671942→0.334078m`、mean3d `0.451104→0.229636m`；epoch2 covariance diag 已贴近 upstream 但未逐位，convergence/cross-covariance transient 继续 task68
- 新登记：`maxinno=0` 的 upstream disable-gate guard 未移植；当前 oracle innovation=50 未激活

**P2 第四十四刀状态（12-24 realtime SPP IFLC observed-code frequency/TGD fidelity 落地）**：
- upstream `prange` IFLC 改用 observed `OBSCODES` 的 `sat2freq/code2freq` band，不用 slot nominal frequency；LG290P BDS code40/42 实为 B1I/B3I（1268.52MHz），Rust 原近似 B2a（1176.45MHz）并漏掉 BDS/Galileo TGD correction
- `SppObs` 新增 `code/code2`，realtime/postpos conversion 已贯通；BDS frequency-weighted TGD、Galileo F/NAV differential BGD、zero-frequency satellite drop、gettgd storage-order first-entry scan 均按 upstream。QZSS slot-frequency override 仅 metadata-less fallback
- direct upstream oracle：BDS synthetic `prange` 修前差 `-1.160m`，落地后 `<1e-9m`；Galileo I/NAV/FNAV 两值同精度一致。LG290P 首 PPP 位置差 `0.035→0.014m`，mean3d `0.270555→0.264454m`、tail10 mean `0.073896→0.063186m`；`(Q,ns)` 仍 1 mismatch，收敛 transient 继续 task68
- aligned raw rover+CLAS replay 守恒（122/122 `(Q,ns)` exact、max3d `0.000111m`）

**P2 第四十三刀状态（12-24 realtime PPP SSR-aware SPP seed fidelity 落地）**：
- upstream `rtkpos` seed semantics 定罪：PMODE_PPP 保留 `sateph=SSRAPC/SSRCOM`，只有 PPP-RTK/VRS private copy 强制 broadcast；Rust seed 原无条件 broadcast，产生 GLONASS `+25m²` variance 与 seed clock/geometry 偏差
- seed 现在用 realtime `nav_ssr_ch` + `satposs_ssr` transmission-time positions 调 `pntpos_ext`；red-green 用 valid zero SSR vs 30m SSR clock 证明 seed 真消费 SSR，missing SSR 不再 broadcast fallback。outsingle suppression tests 改为 orbit/clock-valid 但 bias-invalid 的 upstream-shaped PPP failure lane
- LG290P：首历元 SPP sigma 与 upstream 逐位一致、GLONASS clock seed 18.197m vs upstream18.291m（修前22.91m）、首 PPP 位置差 0.035m/首 covariance 末位级一致；全窗仍 max3d0.670188m/mean0.270555m、`(Q,ns)` 1 mismatch，收敛 transient 与 covariance display 收口继续 task68
- aligned raw rover+CLAS replay 守恒（122/122 `(Q,ns)` exact、max3d0.000111m）

**P2 realtime QGC/RTCM multisystem decode 前排状态（12-24）**：
- LG290P embedded RTCM 所需的 Galileo/SBAS/QZSS/IRN MSM4-7 dispatch、MSM compact-cell cursor、BDS/QZSS/Galileo ephemeris decode 与 Galileo F/NAV second-set storage 已按 upstream 对齐
- 真实 byte oracle：MSM epoch fixture 只返 1 个 ret1、`obs.n=48` 且 key code/P/L/D 精确；三帧 ephemeris fixture 覆盖 BDS sat106/QZSS sat97/Galileo sat62；whole-file scan ret2=126 与 upstream C oracle 完全一致
- 剩余：persistent realtime PPP shell 数值 oracle、early SPP usable-satellite/ephemeris-selection parity、IFLC 官方 lane

**P2 第四十刀状态（12-24 realtime satposs SSR transmission-time integration 落地）**：
- `mrtk-models::ssrpos::satposs_ssr` 新增 upstream `satposs` SSR lane orchestration：扫描前五个 engine slots 的首个非零 pseudorange，`obs.time-pr/c` 初估 transmission time，先求 broadcast clock 再二次平移 evaluation epoch，最后调用既有 `satpos_ssr`；service clock 为 0 时按 upstream fallback 重取 final broadcast clock、`dts drift=0`、variance=`STD_BRDCCLK²=900`
- `ephclk_rt` 覆盖 GPS/GAL/QZS/BDS/IRN broadcast polynomial clock 与 GLONASS `geph2clk`；ephemeris selection 固定用 observation epoch `teph`，GLONASS `|taun|>1` corrupt-clock gate 与 upstream 一致。SBAS clock lane 仍明排除
- upstream direct synthetic oracle：GPS SSR APC transmission-time chain position/velocity/clock/ variance 与 Rust 在 `2e-8m/2e-9m/s/1e-15s` 内一致；GLONASS 同精度一致且 corrupt-clock reject 贯通；no-pseudorange/no-broadcast 均空解
- 剩余：persistent realtime PPP shell 将该 helper 接入 rover epoch，`PrcOpt.sigplan/posopt/tidecorr→PppOptions` mapping、LG290P est-stec oracle replay

**P2 第三十九刀状态（12-24 realtime PPP observation/code conversion 落地）**：
- `mrtk-rtksvr::ppp_realtime::obsd_to_ppp_obs` 新增 realtime `obsd_t`→RINEX-facing PPP row conversion：upstream 当前 `mrtk_sigplan_resolve` 是 engine-slot identity，因此不重排 slots，只按 `nf` 复制前 nf 个 slot；OBSCODES index→two-character packed code，SNR 按 `SNR_UNIT` 回 dB-Hz，L/P/D/LLI/rcv/time 保留
- `mrtk-ppp` 新增 `PppOptions.sigplan` 与 `freq_of_obs`：upstream `sat2freq/code2freq` 语义改为 observed-code band 决定频率，而不是 slot nominal frequency；band 不在 configured signal plan 时频率为 0
- upstream direct probe oracle：GPS slot1 observed L5X 在 default plan 下 `1176450000.000`、L1+L2 trimmed plan 下 `0.000`、L2W 在 trimmed plan 下 `1227600000.000`；GLONASS unknown FDMA channel `0.000`、upstream shifted `fcn+8=8/9` 时 `1602000000.000/1602562500.000`。Rust red-green tests 同值贯通
- regression：synthetic conversion 2 slots 精确；真实 `malib_sbf_posseed.sbf` sigcfg rows 转换后 GPS L2W/GLO L2C/GAL L5Q/QZS L5Q packed codes 正确且 slots 不重排；mrtk-ppp suite 与 aligned raw rover+CLAS replay 守恒（max3d `0.000111m`）
- 剩余：persistent realtime PPP shell、`PrcOpt.sigplan→PppOptions` start-time mapping、LG290P est-stec oracle replay

**P2 realtime PMODE_PPP shell 勘察定案（12-23 task61）**：
- upstream `rtkpos` chain 已确认：rover SPP seed 先行；`mode>=PMODE_PPP_KINEMA(6)` 用 fresh `sol.rr` 调 `miono_get_corr`，再 `pppos`；`pppos` 内部 `udstate_ppp→satposs(transmission time)→prefit/filter/postfit→AR/update_stat`，solution covariance 从 validated `Pa` 或 float `P` 写出
- Rust 已有前排：`Ppp` persistent filter、`const_iono_corr/prev_qr`、generic `satpos_ssr`、MADOCA SSR measurement biases、`miono_get_corr` 与 realtime correction ingress。shell 仍缺：receiver `obsd_t.code` OBSCODES index→RINEX packed code conversion、`satposs` SSR transmission-time orchestration、persistent `Ppp` ownership、`PrcOpt→PppOptions` mapping、solution ns/qr/stat writeback
- oracle lane 定案：LG290P release asset `lg290p-v1.tar.gz` 可下载且 SHA256 验证（`2796c619…c0fb`）；官方 MADOCA lane 是 IFLC(`dual-freq`)，当前 Rust PPP 不支持，因此不作为第一数值 oracle。第一 realtime shell oracle 采用同一 10min QGC stream + upstream modified conf `ionosphere="est-stec"`，与 Rust uncombined PPP 对齐；IFLC 官方 lane 与 L6D PPP-AR/IONO end-to-end 仍后续
- 切分次序：sigplan/code conversion → `satposs` SSR transmission-time integration → persistent realtime PPP shell → LG290P upstream-oracle replay

**P2 第三十八刀状态（12-23 MADOCA generic SSR positioning primitives 落地）**：
- `mrtk-models::ssrpos` 新增 upstream generic `satpos_ssr`：broadcast position/velocity/clock 的 1ms finite-difference 基线、iod consistency、service UDI/age gates、RAC orbit correction、high-rate clock、invalid correction magnitude、broadcast-clock transmission-time correction、PVS/B2B special age lanes 与 `var_urassr`；`SsrReference::Apc/Com` 对应 upstream `EPHOPT_SSRAPC/SSRCOM`
- `mrtk-nav::mcssr` 全量移植 MADOCA bias reference-signal table；`mrtk-ppp::ssr_meas` 移植 upstream SSR `corr_meas` bias semantics：nonzero bias 优先于 valid flag、zero-bias/invalid-flag drop、invalid sentinel drop、GPS L5Q→L5X fallback、GLO missing phase-bias 不丢 carrier；`ppp_epoch/udbias/udiono/ppp_res` 已在 `correction=CORR_QZS_MADOCA` 时消费该 bias/drop lane，raw carrier+pseudorange presence gate 与 upstream corr_meas 的 first-iono-free-pair no-sufficient-data whole-satellite skip 均执行
- upstream direct synthetic oracle：APC/COM position、velocity、clock/drift/variance 与 Rust 在 2e-8m/2e-15s 容差内一致；IOD mismatch、61s orbit age、96s service UDI extension、oversized orbit correction gates 均一致。SSR measurement oracle确认 float32 code-bias quantization（P0 `22222222.123000003397`）、valid/drop/sentinel/L5 fallback 行为
- synthetic PPP integration 证明 biased MADOCA measurements 经 SSR correction 后与 unbiased IGS reference 的 position/iono/ambiguity states 在 1e-8 内一致；空 SSR store 或第一电离层-free pair 任一 corrected measurement 缺失使 measurement/satellite upstream-style dropped。aligned raw rover+CLAS replay 守恒（122/122 `(Q,ns)` exact/max3d `0.000111m`）
- 剩余：realtime PMODE_PPP shell/persistent engine、receiver code index→PPP RINEX packed code 的 sigplan-aware conversion、satposs SSR transmission-time caller integration、SSR discontinuity slip detection、IFLC PPP、postprocessing MADOCA chain、SBF L6D+L6E end-to-end oracle

**P2 第三十七刀状态（12-23 MADOCA `const_iono_corr` PPP constraint core 落地）**：
- `mrtk-ppp` 新增 upstream `const_iono_corr`：system-bias 估计、age/std/exclusion gates、`-IONOCORR_*` overrides、ENU `prev_qr` convergence skip 与 virtual rows v/H/var；`ionocorr/pppopt/prev_qr` seam 已接入 prefit residual 尾部，postfit 不追加
- upstream direct synthetic oracle：`nv=4` rows `(v,var,nz)` `(0,0.04,11)/(-0.0045,0.0484,70)/(0,0.0529,106)/(0.0045,0.0676,71)`，`bsys=0.3050/0.6065/0.7830`；override `nv=1,var=0.1`；small covariance skip、ENU anisotropic non-skip 均一致
- synthetic PPP integration 证明 constraints 只在 `ionocorr=on` 时改变 iono states；`ionocorr=off` PPP/post lanes 与 aligned replay 守恒（122/122 `(Q,ns)` exact/max3d `0.000111m`）
- 剩余：generic `satpos_ssr`、SSR `corr_meas`、realtime PMODE_PPP shell/receiver conversion、IFLC PPP、postprocessing MADOCA chain、SBF L6D+L6E end-to-end oracle

**P2 第三十六刀状态（12-23 QGC HAS/B2B correction redirection 落地）**：
- upstream service ownership 对齐：restart 先丢 stale HAS/B2B context，再按 `correction=gal-has(4)/bds-b2b(5)` 独占分配；server nav selection 同步 B2B→BDS B-CNAV1、PVS→GAL F/NAV（receiver-decoder-side CNAV selection 随缺失 SBF lane 延期）
- QGC ret14/ret18 接入 service decode/completion copy：B2B raw message→`b2b_input_msg`，receiver-recovered HAS MT1→`has_input_msg`；copy gate 为 upstream input-update+iod consistency+1ms freshness，复制入 `nav.ssr_ch[0]` 并消费 service-side update
- regression：真实 `qgc_lg290p.bin` B2B GPS PRN1 exact values 贯通；synthetic HAS orbit-only negative（iod mismatch 不复制/update pending）+clock positive（orbit/clock copy/update consumed）；allocation/restart contract 绿
- conservation：aligned raw rover+CLAS replay max3d 0.000111 不变
- 剩余：SBF HAS page staging/BDSRawB2b/BDSCNav1、HAS/B2B positioning consumption、PVS、MADOCA positioning consumption、RTCM3 SSR decoder、station antenna mirror、UBX observation lanes、完整 2ch measurement merge/pbslip[ch]、console/NMEA/stat

**P2 第三十五刀状态（12-23 MADOCA/L6E ret15 SSR ownership/update 落地）**：
- upstream `rtksvr_ssr_applicable/update_ssr` 对齐：HAS/B2B/PVS correction owner 与 CLAS owner gate、orbit/clock iod consistency、current/previous broadcast IODE gate、`nav.ssr_ch[0]` copy 与 `nmsg[7]` 计数全部接入 realtime `decoderaw`
- production input ownership adaptation 登记：Rust protocol decoder SSR stores 分离在 Raw/UBX/DGS/QGC/raw-L6E state，update boundary 按 format 选择；DGS production lane 现在无外部 hook 也会用自身 store decode L6E SSR
- upstream once-only `init_mcssr(rtcm[0].time)` 接入；Rust 登记为 server-scoped adaptation（替代 upstream process-global mcssr channel）并随 start reset
- regression：真实 SBF/UBX/DGS container 首个 ret15 与由真实 SBF 抽出的 raw `STRFMT_L6E` stream 均把 sat3 IODE42 orbit/clock 贯通到 `nav.ssr_ch[0]`；IODE mismatch negative、iod mismatch update preservation、CLAS/HAS/B2B/PVS ownership matrix 全绿
- conservation：aligned raw rover+CLAS replay max3d 0.000111 不变；full workspace tests 144 suites/369 passed 全绿
- 剩余：MADOCA positioning consumption、HAS/B2B page routing、RTCM3 SSR decoder/storage、station antenna mirror、UBX observation lanes、完整 2ch measurement merge/pbslip[ch]、console/NMEA/stat

**P2 第三十四刀状态（12-23 MADOCA/L6D ret16 redirection 落地）**：
- upstream `rtksvrthread` MADOCA iono redirection 对齐：container input 的 ret16 整帧按 L6 header PRN 200/201 路由到 per-PRN `mdciono` slot；首个有效 rover/raw time 只锚定一次 GPST week，250 container bytes 全量 feed，completed valid region 拷贝入 `nav.pppiono` 后按 upstream 清空 decoder-side `rvalid/avalid/sat.t0`
- `rtksvrstart` lifecycle 对齐：`CORR_QZS_MADOCA(3)+ionocorr+IONOOPT_EST(4)` 才分配 `mdciono` 与 `nav.pppiono`；restart 时旧 decoder/store 先失效，不满足条件保持空
- 解码器 fidelity 连锁修复：MT1 coverage 的 8-bit Region ID 原先只跳过未存，导致所有 region 落 rid0；现按 upstream 写入 `mdcl6d->rid`
- red-green regression：真实 `l6route_iono.sbf` production `decoderaw` 实现前 `nav.pppiono` 无 region；落地后 Region ID 1/3/4 分别入对应 slot，store 内 valid area 与 satellite STEC timestamp 贯通，decoder-side post-copy invalidation、allocation contract 与 restart state reset 均由 public rtksvr seam 断言
- conservation：aligned raw rover+CLAS replay regression、container CLAS lane 与 full workspace tests 守恒
- 剩余：MADOCA positioning consumption（`miono_get_corr` 入 PPP）、HAS/B2B、station antenna mirror、UBX observation lanes、完整 2ch measurement merge/pbslip[ch]、console/NMEA/stat

**P2 第三十三刀状态（12-23 QGC embedded RTCM mirror 落地）**：
- upstream `rtcm_to_raw` 对齐：QGC embedded RTCM3 completed observation/time 与 ephemeris 从内部 RTCM decode store mirror 到 receiver-raw lane，`decoderaw/update_obs/update_eph` 可消费
- red-green：NAV-TIME + RTCM3 prefix production `decoderaw` 实现前 rover buffer 无观测；落地后 rover ring/rover clock/server nav table 贯通
- 剩余：完整 2ch measurement merge/pbslip[ch]、MADOCA/L6E ret16 redirection、HAS/B2B、station antenna mirror、UBX observation lanes、console/NMEA/stat

**P2 realtime PPP numeric-parity 刀状态（12-24 SPP warm-start 落地——numeric display parity 收口）**：
- upstream `estpos` 的 local-x ownership 已补齐：rtksvr 每历元把 previous `sol.rr[0..3]` 重新写入 SPP scratch xyz，clock/inter-system states 从零重启；不再沿用 pre-PPP SPP state
- direct evidence：`1796365217` upstream/Rust SPP init 原先 x 分量差约 6.5m、3D 差约 9.8m（正是 first PPP correction 量级）；落地后 `1796365216/5217/5233` exact-time filter input `x/v/H/R/P` 全量 bitwise exact
- canonical LG290P x2 oracle：584/584 `(Q,ns)` exact，position/covariance display zero-diff，且全部 data rows byte-for-byte identical；task68 realtime MADOCA PPP numeric/convergence/covariance display parity 按该 lane 收口。默认 `.pos` header spacing 已在后续 output-formatting 小项修复；动态 out-timeform/timeu 与 SOLF_XYZ/ENU/NMEA/stat 仍后续
- regression：`spp_seed_restarts_xyz_from_solution_and_clock_states_from_zero` 落地；full verification 153 suites/446 tests 全绿

**P2 realtime PPP numeric-parity 刀状态（12-24 nutation arithmetic 落地）**：
- upstream `eci2ecef` nutation series 是 forward accumulation，且最终 scale grouping 是 `dpsi*(1E-4*AS2R)`；Rust reverse accumulation 与 `(dpsi*AS2R)*1e-4` 都是 bitwise-visible。row-by-row probe 证明未缩放 series/bit inputs 一致后，残差定罪在 scaling grouping
- direct scanner red-green：修前 realtime LG290P 时间窗 row458/89/829 的 matrix entries 各差 1 bit；落地后前 1200 秒 `eci2ecef` full matrix+gmst 与 upstream 0 bit mismatch，同窗口 `sunmoonpos` sun/moon+gmst 0 bit mismatch。`eci2ecef_nutation_arithmetic_is_bitwise` regression 落地；scanner 未提交
- BLAS FFI 替换 3x3 `mm` 的实验对这些残余 rows 无影响，未采纳；realtime replay impact 待本轮 x2 rerun

**P2 realtime PPP numeric-parity 刀状态（12-24 broadcast-eph sincos 落地）**：
- upstream `eph2pos` 的 paired trig 在 GCC `-O3` object 中确实走 glibc `sincos`；realtime G08 fixture 证明 `sin(i)` 单调用与 `sincos` 可差 1 ulp。首轮 CI 证明 Rust `f64::sin_cos` lowering 不稳定，因此 broadcast path 现在对 upstream 合并的全部 paired trig 显式走 glibc `sincos` FFI；canonical host direct oracle position bitwise exact，38,400 个 GPS evaluations release 临时扫描无 `rs/dts` bit mismatch。ubuntu-26.04 CI glibc 的 sincos bit 不同已登记为 host-libm exception，regression 对 z 使用 host-generated oracle
- x2 oracle rerun：584/584 `(Q,ns)` exact；mean3d `0.0014805m`、max3d `0.0055357m`、tail10 `0.0028391m`；covariance mean/max max-field diff `0.0001012/0.0007m`。display closure 未结案，下一刀继续用 high-precision input boundary 分离 SSR correction/trop/iono/covariance propagation，而不是按 x2 单次 replay 噪声调参
- `model_phw` 既有 upstream oracle 已收紧到 exact-bit assertion；full verification 153 suites/444 tests 全绿

**P2 realtime PPP numeric-parity 刀状态（12-24 solid-tide arithmetic 落地）**：
- `tidedisp` reverse `dot/norm` 与 upstream `K2` multiplication grouping 已 bitwise 对齐；direct solid/solid+pole vectors 已从 1-2 ulp 差收口到 bitwise exact
- scale-literal 修复后的 x2 run：584/584 `(Q,ns)` exact；残余 position/covariance 仍是 mm/sub-mm display-level nonlinear propagation差，下一步用含 tide 修复的 oracle rerun 与 high-precision matrix boundary 分离 residual source

**P2 realtime PPP numeric-parity 刀状态（12-24 RTCM ephemeris scale literals 落地）**：
- Galileo RTCM 1046 `f0` 的 1-ulp 输入差已定罪为 truncated decimal scale literal transcription；`P2_34/P2_59/P2_66` 已按 upstream bitwise 修正。修复前 satellite position/velocity/SSR clock chain 本身已 bitwise exact，因此该常量是当前 first divergence 的直接输入源
- 剩余：修正后 realtime x2 numeric oracle、PPP covariance ill-conditioning 下残余 host/input sensitivity、tide/trop rounding 与 output flush/oracle harness 稳定性

**P2 realtime PPP numeric-parity 刀状态（12-24 invalid-row temporal scan/upstream arithmetic 落地）**：
- SSR geometry invalid 的 rover rows 仍按 upstream 进入 `udstate_ppp` temporal scan；`dot/norm` reverse accumulation 与 `gfmeas` cycle-domain subtraction 已落到 SSR/PPP/geodist/GLONASS 链
- ep28 matrix 的 sat38 bias covariance structural gap 已从 `1e-8m²` 收到 `2.1e-11`；first-epoch realtime SPP satellite positions 33/33 bitwise exact，但 Galileo clock `1e-11m` 级残差仍会在后续 LSQ seed 中放大到 nanometre 级，task68 未结案
- 剩余：Galileo broadcast/SSR clock velocity arithmetic、tide/trop residual rounding、PPP covariance ill-conditioning 下的 host-kernel sensitivity、full replay unique-output oracle

**P2 第三十二刀状态（12-23 raw CLAS non-PPP decode fidelity 落地）**：
- upstream raw `STRFMT_CLAS` decode 只要求 CLAS context 存在，不按 positioning mode gate；allocation 已无论 mode 对齐，本刀移除 decode 侧残余 PPP-mode gate
- red-green：非 PPP mode 下 raw L6 fixture 实现前 mask/orbit/clock counters 全 0；落地后正常 decode，raw/container focused regressions 守恒
- 剩余：完整 2ch measurement merge/pbslip[ch]、MADOCA/L6E ret16 redirection、HAS/B2B、UBX observation lanes、console/NMEA/stat

**P2 第三十一刀状态（12-23 CLAS week reference fidelity 落地）**：
- `feed_byte` 不再每字节覆写 `week_base`；feed-time week 只做未初始化 fallback。subtype rollover delta 与 shared base 组合在 decode/bank write 全链一致，跨周不再双加一周
- rtksvr raw/container lanes 在首个有效 rover week 对双 channel 一次性 `set_week_ref`；raw lane 初始化顺序置于 upstream 60s rate-limit gate 之后。`anchor_week_ref` 在首个 ST1 decode 点消费 sibling mask snapshot，含半周 forward/backward adjustment
- red-green oracle：单通道跨周 feed 实现前 week2070/TOW5 vs 期望 week2069/TOW5；raw dual-input late-channel 实现前错放 week2069 并触发 causal rate-limit。落地后 ch1 end-of-week ST1/clock 正确保持 week2068/TOW604795；upstream 场景 5-8/12/13/15/16 全绿
- conservation：aligned raw replay、CLAS/container focused regressions 全绿
- 剩余：完整 2ch measurement merge/pbslip[ch]、MADOCA/L6E ret16 redirection、HAS/B2B、QGC embedded RTCM obs/eph mirror、UBX observation lanes、console/NMEA/stat

**P2 第三十刀状态（12-23 container L6 redirection/demux 落地）**：
- upstream `l6_container` 集合精确复现：UBX/SEPT/DGS/QGC 的 ret10/16 跳过普通 SSR `update_svr` 计数；ret10 的 250-byte L6 frame 通过 PRN/pattern `ClasRouter` 逐字节重定向到选定 channel。`l6mrg=0` 单通道锁 first active PRN，`l6mrg=1` pattern0/1 分锁 ch0/ch1
- `rtksvrstart` allocation 对齐：raw `STRFMT_CLAS` 无论 mode 分配；PPP-RTK 下 container/`STRFMT_L6E` 分配；router restart reset。专用 UBX/DGS/QGC byte-machine state 加入 server 并随 start reset（Rust ownership adaptation：upstream 共用 raw/rtcm storage，本端口保持 protocol decoder state 分离）
- correction completion 后的 network snapshot 语义补齐：grid 未选择时 bootstrap scan 全 network；选择后仅 selected network 更新 `current/global/check_grid_status`。raw `STRFMT_CLAS` 车道同一缺口同步修复
- regression：SBF PRN199 single-channel；UBX PRN199/ch0+PRN194/ch1 dual-pattern；DGS first-active PRN195；QGC spec example PRN195；四格式均 correction message decode (`nret10>0`)；start allocation 四分支 contract 绿
- conservation：aligned raw replay regression 仍绿；container fixtures 是 correction-only input，不触发 rover epoch
- 剩余：完整 2ch measurement merge/pbslip[ch]、MADOCA/L6E ret16 redirection、HAS/B2B、QGC embedded RTCM obs/eph mirror、UBX observation lanes、console/NMEA/stat

**P2 第二十九刀状态（12-23 valsol/RAIM FDE/IGG-III robust seed 落地）**：
- upstream `valsol` 落地：alpha=0.001 chi-square 表对标准化 residual（含 rank constraints）验收，GDOP 使用通过 `rescode` 的卫星集合；`posopt[4]`/`maxgdop`/`ign_chierr` 经 realtime TOML/PrcOpt 接线
- upstream `raim_fde` 落地：初次 estimation/validation 失败且输入卫星数>=6 时逐颗排除重试；每个 retry 从 zero `sol_e` 冷启动，以 post-exclusion pseudorange RMS 选最优并把 azel/vsat/resp 映射回原始行
- upstream IGG-III robust 落地：第 2 个 Gauss-Newton step 起、ns>=5 时对 pseudorange rows 做 MAD scale（下限1）+k0/k1 三段权；validation 使用 pre-robust standardized residuals，避免 down-weight 击败 acceptance gate；`enhanced_spp_seed=cn0+tdcp+robust` 强制 k0=1.5/k1=4.0
- upstream direct-estpos synthetic oracle（temporary probe，源码未入库）：clean err=8e-9/ns=10；+100m outlier chi `198.0>22.5` 拒绝，RAIM recovered err=1e-9/ns=9；ordinary LSQ err=81.035561823，robust recovered err=5e-9/ns=10；ign_chierr 接受 outlier，clean/maxgdop=1 因 gdop=3.8 拒绝。Rust public `pntpos_ext` 同几何 oracle 全部通过且 recovered error gate=5e-8
- conservation：aligned replay regression、MALIB SPP deterministic/config lanes 全绿；默认 robust/raim off 车道 bit-identical
- 剩余：postprocessing harness 的 raim/robust 配置接线尚未覆盖、2ch/container/console/NMEA/stat

**P2 第二十八刀状态（12-23 realtime SPP display parity 收口）**：
- upstream `satposs` 的 broadcast-clock transmission-time iteration 是星座通用语义；Rust GLONASS 分支原先直接在 `t-p/c` 评估 `geph2pos`，漏掉 `geph2clk` 后再平移 transmission time，已补齐
- upstream `sol_t::qr` 的 float 存储量子化已补齐；covariance 先落到 float，再经 `soltocov/covenu/SQRT/sqvar` 输出
- MALIB realtime SPP oracle：deterministic position lane 使用半显示量子门（5e-10deg/5e-5m）；自治 TOML→server-thread→solution-file lane 对 8/8 epoch 的全部 whitespace-normalized solution fields 逐 token 精确一致（含 lat/lon/height/Q/ns/covariance/age/ratio）
- 剩余：2ch/container/console/NMEA/stat

**P2 第二十七刀状态（12-23 pbslip phase-bias slip repair 落地）**：
- upstream zdres ±100-cycle repair 落地：persistent `cpc/pt0` continuity 以 `orbit-clock+CPC` 为键，phase-bias generation 在 120s 内跳变且键跳变落入 100±5 wavelength 时产生 ∓100 cycle 的 epoch-local `pbslip`；facility-change epoch 会 suppress repair、continuity 仍按 upstream 更新；跨 facility 不当场修补
- `ddres` 恢复 upstream 的选择性消费：reference/member 只有通过 system/observation/wavelength gate 并实际进入 DD formation 才消费对应 entry；repair 只影响本次 residual formation，upstream 随后在 filter 前恢复 `xp=rtk->x`，因此不是直接状态改写
- MAXREF 交互按 upstream 控制流复现：每个 attempt 都从 pre-epoch continuity 重新检测并把 repair 加到 epoch-local work；已消费 entry 归零，未消费 entry 在 retry 中可继续累积。postfit/TRD reassembly 不重新检测/复用 repair
- regression：纯窗口/符号单元测试、真实 ephemeris+observation integration（+100cy jump → -100cy repair、同 generation one-shot、facility change suppress）、ddres reference/member residual sign/consumption 与 MAXREF used-unused accumulation tests；red-green 已验证（临时禁用 repair 后 integration 按 `0 vs -100` 失败）
- replay349 aligned oracle 守恒但不是机制 oracle：临时 probe 显示正常窗口无自然 pbias event（probe 已移除）；122/122 `(Q,ns)` exact/max3d `0.000111m` conservation 维持
- 剩余：legacy `ppprtk_full` postprocessing duplicate assembly 尚未接同一 pbias detection；2ch/container/console/NMEA/stat

**P2 第二十六刀状态（12-23 MAXREF reference retry 落地）**：
- upstream `niter=1 × MAXREF=2` measurement retry 控制流落地：SND nonlinear validation 或 matrix update 失败时恢复 pre-update `x/P`，把该 attempt 选中的 reference satellites 按 `(system group, frequency/code slot)` 加入排除表后重选次高仰角 reference；`kacc=0` 不再提前硬失败，而是按 upstream `filter2` 语义以 `xp=x/Pp=P` 进入 postfit validation
- 删除非 upstream 的 1cm movement skip：有 reassembly closure 时每个 attempt 都在更新后位置重算 nonlinear SND residuals；`chisq` 按 upstream 每次 validation 直接覆写，adaptive ionosphere process noise 使用本 epoch 最后一次 stage-0 correction
- regression：synthetic first-SND corruption 证明 engine retry 一次后可接收第二 attempt；ddres exclusion regression 证明 `(group,slot,sat)` 排除后选择次高仰角 reference。aligned replay 守恒：122/122 `(Q,ns)` exact、max3d `0.000111m`
- 剩余：2ch/container/console/NMEA/stat

**P2 第二十五刀状态（12-23 aligned replay exact sequence 收官）**：
- `ddmat` 恢复 upstream 每次 AR attempt 重写 `fix` flag 的副作用（invalid 0/candidate1/reference-member2），`restamb` 在 ratio-pass 后即按 `fix==2` 增加 lock/AR count；非 upstream 的 REHOLD 默认重加压约束实验删除
- replay349 不再是 ignored WIP：`golden_rtksvr_aligned_replay_utest` 成为常规 regression，122/122 `(Q,ns)` 与 upstream oracle 完全一致，max3d **0.000111m**（TOW5775）；correction generation activation 与 upstream 同为 TOW5747/5776/5806
- canonical Rust lane 使用 x2 pacing。upstream 自身 x2/x10 `(Q,ns)` 序列一致且位置仅 sub-mm envelope；Rust debug build 在 x10 下受 fixture 首部约 37s tick0 rover burst 的 CPU-throughput/wall-clock 耦合影响，曾让 correction generation 早 1-2 epoch 可用。这是实时回放调度 artifact，不是 CSSR decode bit-width 或 measurement bug
- 剩余：2ch/container/console/NMEA/stat

**P2 第十二刀状态（12-23 PPP-RTK wiring 落地）**：
- rover-epoch correction preparation 已接入 positioning lane；`MeasAssembler`/`PppRtkEngine` 成为 rtksvr persistent state，single-channel semantic-plan PPP-RTK 首历元可解并跨真实下一秒历元连续
- receiver PCV/ISB/grid post-start auxiliary load 已接；fixed-solution `xa/Pa` covariance 输出语义已补
- 仍缺 aligned raw rover+CLAS multi-stream replay oracle，因此当前证据是 server-internal constructed epoch wiring；l6mrg/container demux/enhanced SPP seed/satellite antenna table 仍按 ledger 延期

**P2 第十三刀状态（12-23 tidecorr/OTL 落地）**：
- upstream tidecorr 1/2/3 语义、`readblqgrid` network/gridpoint-keyed BLQ、Gmat/Emat grid ocean interpolation 与 `files.ocean_loading` worker-load 已闭环
- upstream C probe 对照：239Q grid-OTL total ECEF 与 Rust assembled epoch 3e-10m 门内；mode3 rtksvr PPP-RTK 首历元/连续性测试守恒
- 剩余：post harness nearest-four inverse-distance OTL 近似迁移、ERP/geterp、enhanced SPP seed、satellite antenna table、aligned oracle、2ch/container

**P2 第十六刀状态（12-23 enhanced SPP seed TDCP/residual rejection 落地）**：
- broadcast satellite velocity/clock-drift finite difference、TDCP phase-rate/Doppler velocity、LLI+Doppler slip detection、jump rejection 与 20m/7sat iterative residual exclusion 已对齐 upstream；rejected seed 仍写 fresh state、只清 status，dynamics PPP-RTK lane 继续 epoch
- upstream C GPS oracle 前 10 历元：位置 0.5mm、速度 2e-4m/s 门内，TOW230426 jump-reject/下一历元恢复序列一致；semantic-plan QZSS slot1=L2 IFLC frequency wiring 已补
- 剩余：oracle 仍 GPS-only（RINEX nav health/arrival 不代表 realtime QZSS lane）；`valsol`/RAIM/robust opt-in、phase-bias slip repair、satellite antenna table、aligned oracle、2ch/container

**P2 第十五刀状态（12-23 enhanced SPP seed CN0 weighting 落地）**：
- `varerr` Sigma-epsilon C/N0 term 与 rtksvr PPP-RTK/VRS seed overlay 已对齐 upstream；`golden_rtksvr_ppprtk_utest` 仍绿
- 剩余已由第十六刀收口 TDCP/residual rejection；phase-bias slip repair、satellite antenna table、aligned oracle、2ch/container 仍在案

**P2 第十四刀状态（12-23 SIS/IODE adjustment 落地）**：
- per-epoch `clas_osr_satcorr_update` sweep、25s→5s boundary tracking、`adjust_cpc/prc` 与 previous-IODE `adjust_r_dts` 已接入 `MeasAssembler`；`posopt[9]` disable 语义守恒
- integrated real-observation/nav test：受控 correction boundary 下启用/禁用车道 L1 CPC/PRC 差精确等于 `-currsis`；same-IODE 不进 previous-IODE geometry branch；upstream unreachable week-wrap branch 按原样复制并登记
- 剩余：aligned raw arrival-time oracle（整文件预加载 bank 回放已被排除为无效证据）、2ch l6mrg、phase-bias slip repair、enhanced SPP seed、satellite antenna table、container demux

**P2 第二十三刀状态（12-23 causal replay scheduling/filter fidelity 落地）**：
- upstream 60s rate-limited CLAS tail 的 lossy drop、SSR finite-difference clock、meas-mode geometry-free compensation、filter active-state compaction、posterior/vsat-aware fixed-validation chi 已落地；非 upstream worst-row iterative re-update 删除，realtime causal lane 禁用 batch `CORRMAT_T` lookahead hack
- replay349 122-epoch fixture+x10 upstream oracle 已入库；x2/x10 oracle `(Q,ns)` 序列一致，首历元 measurement/residual 已缩到 1e-6m 级，但 exact fix sequence 未 parity。per-component residual rejection/vsat lifecycle 补刀后：当前 Rust 首 fix 5738（upstream 5737）、23/122 `(Q,ns)` mismatches、max3d 0.283m，ignored WIP 明确记录
- 剩余：dropout/early-ns12/5809 float-recovery、MAXREF retry、SND x/P restore、TRD nonlinear post-fix validation、pbslip、deterministic stream stepping、2ch/container/console

**P2 第二十二刀状态（12-23 outage/AR validation fidelity 落地）**：
- upstream `udbias` unconditional outage increment、`udion` active-frequency-pair reset、PAR ratio-pass/fixed-status 两阶段与 innovation-covariance chi normalization 已对齐；raw warmup 不再被误判为 correction-valid tracking
- correction-gap `tupd/outc restore` bridge（5s）与 `fabs(tt)`/bias process-noise-once 语义已对齐
- upstream TOW5722 probe 证明 initial DD pair-set 与 Rust 完全相同；把 upstream 完整 float vector+Qb 喂入 Rust LAMBDA 可复现同一 integer vector/ratio1.207，整数搜索实现排除；剩余 false-PAR 根因缩窄到 covariance/process-noise 与 cm 级 float-state evolution
- 仍缺 dropout 调度闭环与 deterministic aligned replay fixture；exact fix sequence 未宣称 parity

**引擎封装利好**：PppRtkEngine 已系对象化封装（new_dyn 构造）——流式化非引擎手术而系**驱动层搬迁**：
- 现状驱动：main() 2500 行批处理——BTreeMap 预载历元+L6 帧索引调度（epoch n 消费 frames 0..=n+2——l6 录制早于 bnx 2s 的实测对齐）
- 流式目标态：obs 到达即解算——改正流按自身时间戳 pacing 独立消费——**调度语义差异系 P2 核心设计点**（upstream rtksvr 改正以到达时序入 bank 非按历元索引——strict/realtime 行为差异源于此）
- 需搬迁资产：sigplan remap 预处理·channel state（compst/ch）·phw_map·输出格式化（pos/stat/nmea）
- 结构提案：crates/mrtk-rtksvr/src/pipeline.rs——PppRtkPipeline 对象封装预处理+引擎+改正消费——rtkrun 与 ppprtk_full 双端复用（harness 重构保回归）
- 风险：L6 帧到达调度与批处理索引语义不等价——upstream realtime 行为本身就与 post 有 documented 差异——判据需用 upstream rtkrcv 参考非 post 参考

原条目：
1. obs+corr 双流时间对齐（L6/CLAS 流——mrtk-clas decode 已在）
2. 多 channel（2ch merge 变体前提）
验收：rtkrcv_rt_clas 等价物——upstream 参考判据对照。**12-24 已落地并收口 transient/nsat**：`golden_rtksvr_clas239_full_utest.rs` full-hour x10 official matrix PASS，quality/nsat/RMC speed 3595/3595 exact，160030-160137 transient 67/67 display-position zero-diff，ordered exact GGA 3582/3595/RMC 3585/3595；残余仅 161742 one-epoch correction-arrival scheduling boundary 与 extended output 面

### P3——输出管理+console 功能面
1. `.stat` 输出+upstream `INT_SWAP_STAT=86400s` 日切档：PPP-RTK lifecycle/state records/`$SAT` first slices 与 `rtkrcv_rt_clas` sat_usage official matrix 已落地；PPP/RTK-mode records 与 SOLF_STAT 仍缺（文件名虽含时分但轮转间隔是日）
2. ~~NMEA extended GSA/GSV 流~~ ✅ 落地（12-25 task93）：direct C oracle（`/tmp/nmeasatprobe.c` embed `mrtk_sol.c`，未入库）锚定多系统 GSA/GSV exact strings（含 dop/talker/remap/multi-message padding）；`outnmea_gsa/outnmea_gsv/outsolexs`（nmeaintv[1]/screent/maxsolstd gates）落地于 mrtk-post；rtksvr writesol 按 upstream 顺序 primary 后 extended per-stream 写出，ssat 取产出解的引擎（PPP/PPP-RTK）；SPP-only mode 无持久 ssat ownership，暂不发卫星（boundary 登记）
3. TCP console server（`rtkrcv.c` 功能面；当前 upstream matrix 没有四个独立 console CTest，不能再拿虚构的 console 四测试当验收。既有 `rcvcmd.rs/rcvevent.rs` 是早期 speculative scaffold，当前 upstream 无 `rcvcmd.c/rcvevent.c/utest_rcvcmd_events.c` 对应物，实现 console 前必须重新以 `rtkrcv.c` 为准审理，不能把该 scaffold 当 upstream parity 资产）
验收：`.stat`/NMEA direct upstream oracle；console 以 `rtkrcv.c` 行为 probe/命令响应为判据

### P4——55-test integration matrix+判据对齐
逐族复现：baseline MALIB→CLAS core（2019 `rtkrcv_rt_clas` 及该 lane sat_usage、`rtkrcv_rt_clas_sf1gap`、`rtkrcv_rt_clas_rtcm3`、`rtkrcv_rt_empty_epoch`、`rtkrcv_rt_dgs_clas`、`rtkrcv_clas_l6gap` 与 handover 六案例已落地）→MADOCA/HAS/B2B/PVS；先复现 replay+position gates，再按各族 twin `.stat` 补剩余 sat_usage lanes

## 风险与纪律
- wall-clock pacing 测试对宿主负载敏感（upstream 自身 flaky——文档明判）——判据复现须容忍时序噪声
- 引擎行为已由 post 车道验证——rtksvr 增量价值在**实时调度语义**（缓冲/延迟/过时改正处理）——非数值精度新信息
- 不改引擎数值行为——调度壳纯新增

## 价值评估（诚实）
55 测试覆盖面上最大单项，但引擎数值已验证——实时语义的 fidelity 复现系主要增量。工作量预估 3-5 满产能窗口（P1 1 窗口·P2 1-2·P3 1·P4 1）。
