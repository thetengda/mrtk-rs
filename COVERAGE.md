# COVERAGE — upstream reproduction matrix

校正日期：2026-12-25
兼容性锚：MRTKLIB `develop @ b9bf8206`（448 个 ctest，其中 114 个 `utest_*`）。

> 2026-12-24 版误把 `main @ 62f07aa` 的 391/79 矩阵当成项目锚，并称 448/114 为“过时侦察”。该说法已撤销：448/114 才是 README/design 以来使用的 develop 锚。upstream 当前 `develop` 已继续前进；新增量见文末 roll-forward 节，不计入本锚。

## 判据定义

- ✅：upstream 官方语义等价物在当前仓库可执行并有证据通过。
- 🟡：有实质 lane 或主干证据，但不是完整 upstream 矩阵；或关键车道被 `#[ignore]`/依赖本机数据，默认 CI 不验证。
- 🔴：主体缺失、明确失败，或只有 scaffold/fixture contract。
- ⚪：未系统审计。

`cargo test --workspace` 的 856/0/47 ignored**不是** upstream matrix 通过率。47 个 ignored 中包含多数 full-hour realtime/behavioral-gate 车道和外部 IGS 数据依赖 golden；这些车道只有显式 `--ignored` 且数据齐全时才构成 fidelity 证据。

部分既有 oracle 的 provenance 记录为 `main @ 62f07aa`（尤其 rtksvr/post twin/stat oracle）。在重新按 `develop @ b9bf8206` 采收或证明两套 oracle 输出一致前，它们只能作为 provisional oracle，不能当作 b9bf 锚的最终证据。

## b9bf 448-test matrix 总览

| upstream 类别 | 数量 | 当前状态 | 摘要 |
|---|---:|---|---|
| `utest_*` | 114 | 🟡 | 许多名称有 grouped/partial lane，但尚未做逐 `utestN`/逐断言一对一审计。`rcvcmd_events` 仅 base/reader-exclusion 切片；errbuf/holds/collector/edge cases 未对齐。`t_time` upstream utest1-11 assertions已闭合；`t_matrix` upstream numerical utest2-5/7-9 assertions已闭合（utest1/6为C allocation/copy plumbing）；core smoother primitive已有upstream oracle但post backward driver未接；`utest_gzip_zlib` upstream assertions已闭合（literal `.gz/.GZ` dispatch、plain/corrupt `.gz` rejection、extensionless gzip-magic non-decompression、vacuous body comparator与working-file preservation）；`t_misc` reppath/reppaths/bit get-set与expath 1024-byte output omission assertions已闭合（`utest1`其余expath调用为upstream print-only；core CRC/decode_word primitives另有upstream oracle，RTCM2已切到core word/bit primitives）；`t_freqidx`全部ordering/preservation/GLONASS no-G3与E5a+b roundtrip assertions已闭合；`t_ionex` interpolation/error-path/wildcard/DCB dense oracle已闭合；`seleph` system-specific MAXDTOE（GAL/BDS长窗口、GPS/QZS/IRN +1s）与broadcast `eph_for`→full `seleph`/Galileo I-F NAV selection已按upstream regression闭合。 |
| `claslib_ppp_rtk*` | 44 | 🟡 | 主干与多变体已有证据：base、30s、alpha、qzs_ar_off、regularly（production post oracle）、snrmask、st12、022Q/157U 有 PASS 记录；sf、f9p 垂直、l1cl5 稳态、bnx 双链互差、2023/ma10p仍未闭合；post 2ch correction scheduling/retrieval与mode9 engine dispatch已闭合，full-hour `claslib_ppp_rtk_2ch` 达到upstream官方判据，其余post变体oracle未闭合。 |
| `claslib_vrs_rtk*` | 38 | 🟡 | 消费侧 baseline 强：skip-90 RMS 0.048、fixed 3575/3580、fix delta -0.11% 的记录在案；但变体矩阵、完整生成侧和 upstream 全矩阵未闭合。 |
| `claslib_ssr2obs/ssr2osr*` | 11 | 🔴 | 生成侧主体未移植；当前消费侧使用 upstream artifact，不能 self-generate/self-verify。 |
| 其他 `claslib_*` setup/null-drop/misc | 8 | ⚪/🟡 | fixture/null-drop 局部有 lane；未逐项映射。 |
| `rtkrcv*` | 60 | 🟡 | realtime shell、aligned replay、CLAS/MADOCA/HAS/PVS/B2B/handover/l6gap 多条 oracle lane 已建；多数 full-hour behavioral gates ignored。console/TCP、output management、SOLF_STAT、RTK-mode stat、scheduler parity 未闭合。 |
| `igs_*` + `igsrts_*` | 36 | 🟡 | SP3/CLK/OSB 与 PPP/PPP-AR 主干有实质验证；SP3 std/time-system/system-id、velocity rows/std、wildcard/combpeph覆写与zero-row guard、prediction bits（含type-V velocity flags）、cross-file bfact/tsys state与fixed-ns malformed/extra/missing-row consumption已有upstream oracle，postpos多文件合并与readpreceph-style wildcard/.eph/content-driven CLK input scan已接入（velocity rows上游本身无consumer）；CLK parser/wildcard/combpclk、postpos+pppseries global epoch-grid reconstruction、endpoint-zero outage、active-CLK outage与规则interior gap已有oracle；peph variance、CLK override、opt=0/1 unified peph2pos与postpos satellite APC position已有oracle；posopt0 satellite PCO/PCV与receiver antenna measurement correction已接入postpos precise driver但rtksvr/pppseries未接入；configured BDS-2 system/frequency selection已接入PPP frequency/ANTEX与postpos APC lane并有upstream oracle，其他consumer未审计；ERP/DCB/FCB reader与ERP tide lane已有oracle/接线；FCB/DCB consumer wiring、真实产品end-to-end、peph degraded/gap status、IFLC/antenna-missing variants 未完整；postpos rover `anttype="*"` station-header substitution已接入并有单元/probe证据；IGS-RTS RTCM-SSR post lane已有upstream oracle（80/80 rows byte-equal），PPP `posopt3` eclipse gate与BLOCK-IIA限定已按upstream接线。 |
| `madocalib_*` | 26 | 🟡 | L6E/L6D decode、rtksvr ingress、post SSR chain 已有实质进展，LG290P canonical lane 有 byte-level 记录；upstream 26-test harness/持久 oracle 未一一复现，local combined/station correction链缺。 |
| `post_*` | 25 | 🟡 | forward single/relative/PPP/MADOCA SSR drivers 存在；RINEX obs/nav input wildcard expansion/same-rcv grouping、no-obs/no-nav failure semantics、`sortobs`/`uniqnav` input dedup、satellite `file-dcbfile`→SPP consumer与precise-product pattern scan与mixed CLK early-abort quirk、static `file-biafile` precedence、RINEX3 `rnxopt` signal-priority wiring、canonical navsys mask（GLO0x04/IRN0x40/SBS输入过滤、dynamic BDS-2 bit；SPP/PPP/MADOCA input grouping统一）、`screent` ts/te/ti筛选（DTTOL0.025、绝对GPS interval grid、120/60 oracle）、PMODE_SINGLE iono/trop默认语义、off-model iono/trop先验方差、receiver-clock corrected solution time/`dtr`秒单位与solver`xclk`米单位拆分、postpos outheader、SPP `qr`输出接线（RINEX2 120/120历元完整.pos byte-equal oracle）已有oracle/regression；RTK common-ns/`qr`/float age output wiring、`POSOPT_POS/SINGLE/FILE/RINEX` base-position selection+ref-pos header、POSOPT_SINGLE missing-base fatal session error与rnx2rtkp no-config kinematic baseline、PMODE_FIXED explicit/SINGLE/FILE/RINEX rover pinning、RINEX ANTENNA DELTA H/E/N base/rover offset、PMODE_MOVEB per-epoch base SPP/velocity time sync、output createdir、POSOPT_RTCM postpos no-op/SOLQ_NONE suppression、upstream valpos non-rejecting quirk与static-single aggregation/static udpos已有oracle（kinematic 120/120 position+covariance显示一致，118/120行全文一致且残余仅2个ratio末位舍入；static single唯一solution行全文一致；RTK backward 120/120 solution rows全文一致；RTK combined 118/120行全文一致且残余同样仅2个ratio末位舍入）；RTK multi-tu static-single aggregation、exact-boundary empty unit status与first-unit header obs span已有upstream oracle（完整.pos byte-equal）；`reppath`全时间关键字、`reppaths`跨session时间枚举、逐unit input reread、time-keyed逐unit output splitting/append-header、first-empty-unit continuation与header input-file expanded-list已有单元/端到端oracle；rover/base `%r/%b` keyword nested sessions、missing-first continuation与two-valid-rover unkeyed-output overwrite upstream quirk已有oracle（t_postpos_status逐断言级）；precise-products PPP seed shared-`sol` warm state与`vare+varc` weighting已按upstream闭合；PPP post output qr/stat/ns/age/ratio已按update_stat接线并有单元regression（尚无新end-to-end数值oracle）；BINEX `.bnx` postpos input dispatch/obs+self-contained nav已有upstream oracle（581历元SPP solution rows全量hash一致且完整.pos byte-equal）；broadcast-only PPP `EPHOPT_BRDC` forward/backward/combined已有upstream oracle且在开发/oracle host各120/120 rows byte-equal（跨host CI仅严格非数值字段+毫米级数值fallback）；PMODE_SINGLE按upstream本就始终forward，PPP precise-product soltype数值oracle（forward est-stec/est-ztdgrad与official combined dual-freq/est-ztdgrad均241/241 rows，solution data rows byte-equal；IGS PPP-AR GE亦241/241 rows byte-equal；PPP-AR GPS-only semicodeless为240/241 rows byte-equal且唯一残余是01:21高度0.1mm舍入差；receiver-OSB/unbias coverage-complete lanes均241/241 rows byte-equal；cqbias same-signal fallback与50m Galileo ISB lanes亦241/241 rows byte-equal；ti120长间隔ionosphere-rate lane 61/61 rows且q/ns一致（25行sub-mm数值残余，max0.715mm）；ts-only（-ts无-te）lane 252/252 rows byte-equal；GPS-no-L2 IFLC高slot fallback lane 241/241 rows byte-equal；IGS-RTS RTCM-SSR post lane 80/80 rows byte-equal；time-keyed `.rtcm3` correction-file reopen/swap oracle 7/7 rows byte-equal；post QZSS L6 `.l6/.l6d/.l6e` input recognition/service classification scan已按upstream闭合（含legacy `.l6` CLAS-mode/non-CLAS-mode分叉、`.l6d` iono probing与CLK-scan exclusion）；mode9 CLAS engine retrieval/consumption已接通；IFLC base/gal/glo lanes均119/119 rows且q/ns一致（gal仅1行0.1mm，glo已byte-equal；base残余23行≤0.135mm、gal 1行0.1mm）；postpos PPP `.pos.stat` state output已接入并有gal/glo upstream oracle（level1 forward+backward均238条`$CLK`、952行中gal 944行/glo 924行byte-equal，残余为末位显示差；used/unused receiver-clock语义对齐；level2 `$SAT` record topology/counts精确，gal 1328/1328、glo 4802/4802条，gal 2220/2280行、glo 5207/5754行byte-equal，残余为低高度backward slipc计数偏差与末位显示差）。残余是realtime IFLC高slot fallback端到端oracle、精确NF=1/NI=0 state-layout、Bias-SINEX动态重读/SSR/FCB优先级与trace-only全NFREQ slot准备）、moving-base combined、RTCM3/L6 direct-input header/index mapping等IO副作用、完整 correction-update loop（`block2stat`、多输入/所有权仲裁等）、mode12 真 VRS dispatch未对齐；mode9 PPP-RTK dispatch已接通并通过full-hour 2ch oracle行为判据；mode9 `.pos.stat`已接线并有committed first11/first61 upstream oracle（topology除首历元G07外一致，first61 keyed exact `$SAT`2353/4020，数值非byte-equal）。 |
| `fuzz_replay_*` | 23 | 🟡 | deterministic decode-negative corpus regression 已覆盖 ss2/cres/sbf/oem3/oem4 framed lanes；不是 upstream sanitizer/fuzz matrix 的同构复现。 |
| `has_*` + `has296_*` | 11 | 🟡 | extract/convert/keys 与部分 sat_usage lane 有 PASS 记录；position parity 仍有 correction-vintage 残余，HAS-BNC 是 post-anchor roll-forward 新增。 |
| `b2b_*` | 5 | 🟡/🔴 | extract/convert/staging 有进展；positioning consumption 仍有 C33/count 缺口，behavioral gate ignored。 |
| `pvs_*` | 10 | 🟡 | SBF GEORawL5/PVS realtime lane 和 sat_usage 有 PASS 记录；position parity 与完整 SBAS/PVS post consumption 未闭合。 |
| 其余 benchmark/regression/rinex/rnx2rtkp/recvbias/compare/clas/cssr2rtcm3/stream/stat/malib/ma10p/handover/lg290p/southpan/misc | 37 | ⚪/🔴 | 未系统审计或对象缺失。RINEX writer/converter、完整 stream/server、多个应用面和 exact oracle 是主要空白。 |
| **合计** | **448** | — | 分类计数与 `b9bf8206` 的 `ctest -N` 一致。 |

## realtime/rtkrcv 当前证据边界

已有实质 lane，不代表默认 CI 全覆盖：

- `rtkrcv_rt_clas_2ch` full-hour official matrix：PASS 记录（3594 rows/lane、merge `(Q,ns)` 3594/3594 exact、fix 约 98.69%）。
- `rtkrcv_rt_clas` 2019 full-hour：PASS 记录（fix 约 98.83%，abs p68/p95 与 upstream 判据一致）。
- `rtkrcv_rt_clas_sf1gap`、`rtkrcv_rt_clas_rtcm3`：PASS 记录；个别 one-epoch correction-age/arrival boundary 未声称 scheduler parity。
- `rtkrcv_rt_clas_sat_usage_check`：PASS 记录。
- `rtkrcv_handover` 六案例：oracle 已采，6 个 macro lane 全部 ignored。
- `rtkrcv_lg290p_madoca`：canonical realtime PPP 584/584 data rows 曾与 upstream oracle byte-for-byte 一致；behavioral gate ignored。
- `rtkrcv_rt`：realtime satellite-ANTEX wiring/readant ordering与SPP SNR-mask修复后 official gates PASS——R coverage 0.929、rows3637/common3046/missing0、rms3d 0.0322、ref_fix83.72%/test_fix82.53%（delta -1.18%）；upstream replay positional-Q mismatches 1/3637（11:12:05 correction age6 vs age0，wall-clock scheduler边界）。广义scheduler parity仍不声称。
- `rtkrcv_clas_l6gap`：first_fix 14.0s、fix_rate 0.9837 vs upstream 0.9838；83s 主体已消解，残余不独立列大深水。
- `rtkrcv_rt_empty_epoch`：SPP seed SNR-mask修复后完整798行NMEA与upstream replay oracle byte-equal（133/133 GGA exact）；此前mean3d 1.764m源于Rust错误保留G28。
- PPP `corr_meas`、postpos SPP seeds、conventional post-RTK `zdres`、CLAS/PPP-RTK measurement-selection的SNR-mask consumers已按upstream接线（PPP含upstream恒查L1 row的quirk）；IGS precise-products PPP flat-35dBHz rover-mask oracle 241/241 rows byte-equal；GPS-no-L2 IFLC高slot fallback oracle亦241/241 rows byte-equal（postpos）。RTK IFLC engine-integration、realtime IGS fallback端到端oracle与完整realtime VRS dispatch仍是明确缺口；realtime rover conversion已有unit-level fallback接线。
- `rtkrcv_b2b`：IFLC `$SAT` pair-code修复后release lane official+sat_usage gates PASS——`C1 2I+6I` rt29700/post29700 diff +0.000，upstream replay `(Q,ns)` mismatches 0/3451；非byte-exact位置parity不声称。

CLI/rtksvr configuration gate：shared `resolve_correction` validity matrix 已按 upstream 接线；`ppp-kine`+`correction=none` 的 stderr 与 exit status 254 均与 b9bf oracle 一致。direct `postpos` 的 CORR_AUTO inference仍是记录在案的 Rust library-layer 适配，不代表 upstream CLI 允许该组合。

SPP geometry input surface：`satposs`现在在two-slot `SppObs`表示内按upstream用primary否则secondary pseudorange计算transmission-time geometry；measurement residual仍只看primary slot。post conventional RTK/SPP与realtime seed adapters保留primary-missing rows并携带physical secondary pseudorange；核心fallback与post adapter retention均有unit regression。`NFREQ=5`三slot及以上fallback仍受`SppObs`表示宽度限制。

RTK relpos ordering surface：conventional post RTK现在按upstream消费强制SPP seed的position/velocity与rover `ssat.azel`；base `zdres`在satellite selection前执行，rover `zdres`只在measurement iteration的`xp`位置执行，且measurement az/el不再覆写`ssat.azel`。历元入口按canonical satellite number初始化全部`ssat.sys`、统一清空`vsat`并清`snr[1..]`；consumed SPP seed另按upstream `pntpos`清/写`ssat.vs`、primary `snr[0]`与az/el，temporal-update后的unconditional epilogue再为paired rover satellites写入uint16 0.001dBHz `ssat.snr`，并同步low-slip-bit `ssat.slipc`计数；120历元golden保持通过并新增逐种子az/el、dynamics velocity、GLONASS `ssat.sys`断言；ddres也按upstream six-group outer ordering消费`ssat.sys` pairing（mixed GPS/QZSS exact row-order regression通过），并在innovation gate前保存`ssat.resp/resc`、每次调用清 stale residual。SPP失败后的dynamics continuation与`SppObs`三slot及以上pseudorange geometry fallback仍在案。

RTK `.stat` output surface：conventional post RTK现在生成upstream `$POS/$VELACC/$CLK`与level2 `$SAT` records；`sol.time/dtr`由强制SPP seed携带，非dynamics velocity保留SPP TDCP seed，`sol.ns`按valid L1 phase rows计数并可退化SOLQ_DGPS，fixed acceptance按upstream `manage_amb_LAMBDA>1`，fixed-solution postfit在`xa`重算ddres且不使用covariance innovation relaxation。b9bf RINEX3 level2 oracle共1860行，1859行strict byte-equal；唯一残余为00:39:30 float-state `$POS` z坐标0.1mm末位差，测试只normalize该精确token。此slice另定罪修复`restamb` ambiguity tail未真正用integer DD bias重建的隐藏缺陷。可选`$ION/$TROP/$HWBIAS` rows、`ssat.code` trailing field与RTK velocity covariance仍未闭合。

SPP `.stat`/`post_sys_override` surface：PMODE_SINGLE现在也生成upstream `$POS/$VELACC/$CLK`与level2 `$SAT` records；RINEX3 fixture b9bf oracle共1110行且1110/1110行byte-equal。`postpos_single`另按upstream补接`tdcp/tdcpjump/thresdop/rejethres/rejeminsat/raim_fde/maxgdop/robust/robustk`配置；external MALIB regression lane repeated `-sys G -sys J`生成systems exactly `GJ`并复现upstream topology counts（`$POS`3600、`$SAT`33320），其中`$POS/$CLK`均3600/3600、`$SAT`33319/33320一致，唯一`$SAT`残余是J04在2328/385283的0.1mm末位。进一步定罪并修复post TDCP架构偏差后，同一MALIB lane `.pos.stat`已达44119/44120行byte-equal：`$POS/$VELACC/$CLK`均3600/3600、`$SAT`33319/33320，唯一`$SAT`残余是J04在2328/385283的0.1mm末位；`.pos` NMEA仍有42/7200行longitude末位/校验和差异（21个历元的GGA+RMC成对出现），不能声称full byte parity。

Signal-plan surface：`utest_t_sigplan`已按b9bf逐断言闭合——per-solver plan独立性、卫星感知BDS-2 row lookup、identity resolver边界、entry accessors空槽归零、entry-code band推导，以及default/claslib layout下RINEX reader slot invariant。记录在案表示差异：RINEX `Obs.code`为packed two-character suffix而raw receiver lane使用canonical small integer，`canonical_obs_code`桥接；SNR以dBHz f64保存但保持upstream uint16 0.001dBHz quantum，`obs_snr_units`恢复upstream accessor units。upstream注明其他decoder的BDS-2/BDS-3 table行为不在该utest覆盖面。

Geoid model surface：embedded EGM96、EGM96 15x15' file、EGM2008 zero-inserted little-endian float grids与GSI fixed-width Japan grid已按upstream `t_geoid`逐断言闭合（open failure、embedded/off-grid vectors、truncated-row zero semantics、two-row 10m synthetic oracle）；EGM2008-M10共享同一参数化reader但upstream utest未单独覆盖。

CLI/output surface：rnx2rtkp `-sys` 已按 upstream 只接受G/R/E/J/C/I、使用canonical mask，并且重复`-sys` flags按upstream union accumulation（`-sys G -sys J`有120-row b9bf oracle）；`-v/-s/-d/-b/-c/-i/-h/-t/-u/-e/-a/-n/-g/-r/-l/-l6msg/-ign_chierr/-sta`已有config后override wiring。post output dispatch现在消费`SolOpt`而不是固定LLH；XYZ/comma、DMS、UTC、NMEA、single-mode ENU lanes均有b9bf byte-level oracle。RTK ENU `-l` lane本地对比除已记录的00:40:30 north末位solver residual外byte-equal；CI regression gate为避免host-sensitive final-digit noise而normalize decimal solution fields的末位，不再把该lane作为solver numerics byte gate。`out-height=geodetic`有byte-level oracle；`out-outvel` LLH/XYZ column formatting有byte-level oracle，plain postpos/realtime SPP Doppler velocity也已接入upstream estvel路径，nonzero-Doppler oracle在开发主机已因upstream float `obsd_t::D` quantization修复而byte-equal；CI regression因跨host末位敏感性（机制未定罪）对velocity suffix使用5e-5m/s数值平台容差。upstream datum只控制header label，不做坐标转换；该label已对齐。`-l6msg`的post CLAS mode9 `.l6` consumer已接通；`outopt` echo、SOLF_STAT/GSIF、extended NMEA仍未闭合。

默认 ignored 的 14 个显式重车道：`rt`、`empty_epoch`、`dgs_clas`、`l6gap` 双变体、`has296`、`pvs296`、`b2b296`、`lg290p` 双车道、`clas239`、`clas2ch`、`clas_rtcm3`、`sf1gap`；另有 6 个 macro handover lanes。它们需要显式 release 运行，不能用普通 `cargo test` 结果背书。

## raw receiver 当前证据边界

- NovAtel OEM4 RANGECMPB corpus frame `140` 与 OEM3 RGEB corpus frame `32` 已按 upstream `develop @ b9bf8206` C harness（`NFREQ=5/NEXOBS=5` ABI）采收 oracle；Rust 输出在 code/slot、P/L/D 六位小数、SNR、LLI、epoch time 上全文 exact match。
- OEM3 dispatch surface 已补齐 RGEB/RGED/REPB/FRMB/IONB/UTCB：REPB/IONB/UTCB 使用 upstream corpus seeds 14/16/17 的字段级 oracle，FRMB 使用 corpus seed 54 的合法化变体，RGED 使用合成双频帧的 upstream C oracle；RGEB/RGED/RANGECMPB 输出均为显示精度全文 exact match。OEM4 RAWEPHEM/GPSEPHEM/GLOEPHEMERIS/IONUTC/RAWWAASFRAME/RAWSBASFRAME 已有 corpus/synthetic upstream oracle；OEM4 RANGE、完整 Galileo decoded navigation family（EPHEMERIS/INAVEPHEMERIS/CLOCK/IONO）与完整 QZSS navigation family（RAWSUBFRAME/RAWEPHEM/EPHEMERIS/IONUTC）已有 synthetic upstream oracle；BDS/NavIC ephemeris families 也已有 synthetic upstream oracle；upstream OEM4 dispatch surface 已覆盖，不能声称完整 NovAtel receiver parity。
- UBX RXM-RAW legacy GPS/SBAS lane 已有 upstream rcvraw corpus 前 3 epoch full-row oracle exact-match，`-INVCP/-TADJ` 各有 upstream oracle；RXM-RAWX multi-GNSS lane 已有 synthetic upstream oracle exact-match（含 extended slots、GLONASS fcn、BDS GEO half-cycle、QZS half-cycle/LLI）。RXM-SFRB legacy GPS/SBAS lane 已有 upstream corpus oracle exact-match（48 SBAS ret3 + 9 GPS ephemeris ret2，含 rtksvr mirror regression）；NAV-SOL/NAV-TIMEGPS 与 unofficial TRK-MEAS/TRK-D5 measurement lanes已有 synthetic upstream oracle exact-match；RXM-SFRBX/TRK-SFRBX GPS/QZSS/SBAS/Galileo/BDS D1/BDS D2/GLONASS navigation lanes已有 synthetic or corpus-derived upstream oracle exact-match（含 GLONASS UTC string5；BDS D2 GEO ephemeris覆盖 pages1/3-10）；upstream UBX `decode_ubx` switch 的 10 个 message-id surface 已全部覆盖，且`STRFMT_UBX`已接入shared`input_raw`/Raw ABI且rtksvr直接消费shared Raw（真实RXM-RAW oracle），UBX/BINEX/SS2/OEM3/OEM4/Crescent/SkyTraq/SBF/JAVAD/NVS/RT17`input_rawf` frame-scan/block-read/EOF边界也有upstream-shaped regression；但这仍不等于全部 malformed/negative path、file-wrapper或receiver option parity闭合。
- Crescent bin96 single-frequency measurement lane已有 upstream corpus 前19932 bytes oracle exact-match（23 epochs）；bin95 GPS ephemeris、bin80 WAAS/SBAS、bin94 ion/UTC、bin65 GLONASS ephemeris、bin66 GLONASS raw均有 upstream corpus/synthetic oracle exact-match，bin1 dispatch/length negative path也已覆盖；Crescent upstream switch surface已完整。
- Superstar II完整 upstream corpus `ss2_20080517.log`（262144 bytes）已有 b9bf C oracle全文 exact-match：694 observation events、11 ephemeris events及初始 malformed ret=-1；measurement、UTC/week priming、phase unwrap/lock state与 LNAV ephemeris lane已闭合，但 corpus无 SBAS ret3 witness。
- SkyTraq upstream switch lanes（stqtime/stqraw/stqrawx/stqgps/stqglo/stqgloe/stqbds/ack/nack）已接入 shared-Raw `input_raw`；12个 upstream fuzz seeds checksum-negative surface exact-match，synthetic positive stream的 raw/rawx measurement、GPS/BDS D1/D2 ephemeris、GLONASS ephemeris、page18 ion/UTC字段级 oracle exact-match。LNAV almanac storage depth仍缺。
- NVS upstream type switch（xf5/xf7/xe5/x4a/x4b）已接入 shared-Raw `input_raw`；5个 upstream fuzz seeds event surface exact-match，synthetic positive stream的 x4a/x4b ion/UTC、xf5 measurement、xe5 SBAS、xf7 GPS/GLO ephemeris字段级 oracle exact-match。xe5 SBAS positive也有 synthetic upstream oracle exact-match。
- RT17 packet framing/checksum、RETSVDATA GPS ephemeris/ION-UTC、RAWDATA Type17 concise/expanded/enhanced measurement与multi-page unwrap、Type29 week priming、GSOF time/ECEF lanes已接入 shared-Raw `input_raw`；synthetic positive upstream oracle字段级 exact-match。subtype9/11/14/21在 upstream本身是 ret0 unimplemented stubs，GSOF15 receiver-serial内部状态 depth仍缺。
- JAVAD frame machine、receiver time/date priming、GPS/QZSS/Galileo shared ephemeris、GLONASS NE、SBAS WE、GPS UO/IO lanes已有真实 corpus-derived navigation-only upstream oracle exact-match（48 events）；almanac与 NU/EU/WU/QU在 upstream本身 unsupported。measurement families已有完整真实 262144-byte corpus upstream oracle exact-match（129 epochs/2709 rows）；raw navigation data families已有 synthetic positive/upstream-defect oracle（gd/qd/lD/WD及 uppercase GD/QD upstream len=0 bug witness）；malformed negative-path已有 11-event synthetic upstream oracle；更完整的 resync/TC/option矩阵仍缺。
- DGS真实capture`l6route_ma10p.dgs`经shared`input_raw`/Raw ABI验证：首frame ret10、time/l6tag/ephsat一致，全capture 58个CLAS ret10+2个RS ret-1；rtksvr DGS caller也已迁移到同一shared Raw通道，upstream`input_rawf`无DGS分支因此file input返回-2。QGC shared-Raw ABI已闭合。
- BINEX真实 replay stream `upstream_replay/work349/0627349AB.bnx`已有 upstream decoded-navigation count parity：7200 observation events、163 navigation events exact；GLONASS 0x01-02 lane31条且前3条字段级 oracle exact-match。record0x01 subrecord03/05/07也已补齐，subrecord00为 upstream unsupported stub；record0x01 decoded-navigation switch surface已闭合。
- SBF decoded-navigation真实五-block fixture（GPS/GLO/GAL/BDS/QZS）已有 b9bf C field-level oracle exact-match；angular conversions按 upstream exact PI而非 raw subframe lanes的 truncated SC2RAD。BDSRAW真实 corpus D1 ephemeris+ion/UTC与D2 GEO ephemeris已有 upstream oracle exact-match；PVTGeodetic receiver-position已有真实 corpus oracle exact-match，MeasExtra upstream ret0 stub已显式映射；NAVICRAW synthetic four-subframe ephemeris/ion/UTC oracle exact-match，SBF upstream switch surface已闭合；`sbfqzs_g5`首个MeasEpoch已有60-sat/201-row full upstream oracle exact-match（含SBAS canonical system、QZSS L1Z扩展slot、Doppler float量化次序）；negative-path/downstream depth另列。shared MAXOBS已对齐upstream 96。
- RTCM SSR1-7 classical correction decode与type4076 IGS SSR全subtype decode已闭合（合成upstream oracle）；MADOCA decoder精确ssr_t仍缺；MADOCA L6E SSR full-hour post positioning oracle已闭合到Q序列一致/skip-600 RMS0.001632m（非byte-equal）；navigation ssr_t完整字段/RTCM transfer已闭合；rtksvr RTCM SSR transfer/IODE gate已闭合；postprocessing `update_rtcm` SSR pump已闭合igsrts_ppp deterministic oracle，time-keyword reopen/swap与local iono/trop block transfer仍缺。
- RTCM2/RTCM3 upstream file-input wrappers已闭合：first-event、4096-byte batch与EOF=-2语义均有regression。
- RTCM3 NavIC/IRNSS type1041 ephemeris、type1029 Unicode text与decoded-message counters已闭合；`msgtype`/`msmtype`字符串surface仍缺。
- RTCM3 station message decode/copyback已部分闭合：type1005/1006/1007/1008均有upstream encoder+decoder oracle，QGC embedded ret5 station copyback已验证；完整`sta_t` marker/ISB仍缺；GLO cp-bias type1230 decode/QGC copyback已闭合；rtksvr POSOPT_RTCM type1006 consumption已有direct RTCM3/QGC embedded regression。
- Doppler representation fidelity：upstream `obsd_t::D` float storage已统一接到RINEX parser、shared Raw/RTCM nonzero-write audit面与SPP `estvel`/TDCP consumer；BINEX/RT17 synthetic quantization unit evidence与既有receiver upstream oracle回归通过。中间decoder结构体不要求逐字段相同，但最终shared `Obsd` nonzero Doppler写入已按审计量化。
- RINEX observation representation fidelity：RINEX2/3 readers现在按upstream保留SNR uint16 `0.001dBHz` storage quantum（Rust行仍以dBHz f64表示）、float-Doppler storage与低两位RINEX LLI bits（`&3`，不再只保留slip bit0）；synthetic RINEX2/3 unit lanes覆盖42.1234/42.1235 rounding、65.535+ uint16 wrap、invalid>=100/negative归零、Doppler f32 quantization与LLI digit7→3。raw/RTCM final shared-Obsd SNR conversion已统一为`obsd_snr_u16`并复现开发主机uint16 low-bit conversion edge；BINEX middleware bypass也已量化。RINEX observation row storage已扩到upstream b9bf `NFREQ=5+NEXOBS=5`，primary competition与distinct-code extended spill已有synthetic upstream C oracle；RINEX3 `-xLnn=shift`已按upstream在type dispatch/blank检测前平移所有同code measurement fields（含blank→+shift quirk）并有upstream oracle；RINEX2 convcode后的system-dependent set_index、ver<=2.11逐历元C1/P1/C2/P2 dynamic collision、fixed extended spill、ver>=2.12 static extended assignment、RINEX2 `-xLnn=shift`及shift-before-blank/dynamic quirk已有upstream synthetic oracle；LLI semantic逐协议审计仍未闭合。
- receiver command generator surfaces已闭合：UBX 37-command table有45行upstream oracle exact-match，SkyTraq/NVS配置生成分别有13/11个upstream oracle case exact-match；buffer-size safety差异与`atof` hex-float边界已立案。
- QGC proprietary/embedded-RTCM3 stream已接入shared`input_raw`/Raw ABI：NAV-TIME+PPP-B2b shared事件oracle为`[14]`，`input_qgcf` 4096-byte batch边界有regression，rtksvr删除手工mirror后embedded RTCM obs/time/ephemeris integration仍PASS。完整`sta_t` ret5 copy仍缺。
- `checkpri` 的两个 upstream 可疑分支（GPS `-GL2S`/`CODE_L2X`、BDS `-CL7D`/`idx==0`）按原文镜像并在 ledger task103 立案，未擅自修正。

## PPP-RTK/VRS variant 摘要

| 变体 | 状态 | 备注 |
|---|---|---|
| base 239Q | ✅ | rinex/binex 双车道 abs+rel PASS 记录；RMS 0.066304、fixed 3515/3599。 |
| st12 / 022Q / 157U | ✅ | 主判据 PASS 记录在案。 |
| post 2ch mode9 | ✅ | full-hour upstream判据PASS；fresh upstream oracle 3600/3600 epochs、Q/refid序列全一致、fix均99.86%、3D RMS 0.872cm；`maxobsloss`/`regularly` reset与L2C table consumption已接线，`.pos.stat` topology oracle已闭合；qzs_ar_off official semantic checker直接PASS且QZSS L1/L2/L5/fixed counts与upstream完全相同；30s interval lane已有committed upstream NMEA oracle（119/119 epochs、q/ns/refid全一致、117/119 GGA byte-equal、max0.015cm）。 |
| post l6mrg 1file | ✅ | upstream official compare PASS：3600/3600、3D RMS 4.160cm、fix均99.86%；merge-diff sensitivity PASS（1.932cm ≥2mm）。 |
| 30s | ✅ | 116/120 fixed，gate ≥100。 |
| alpha | ✅ | nb/thres 序列逐字 PASS 记录。 |
| qzs_ar_off | ✅ | freq3=0 等四项逐字 PASS 记录。 |
| regularly | ✅ | production post full-hour oracle：5 resets、5 Single、3575 recovered；q counts/reset-position/ns/refid/age均与upstream一致。 |
| snrmask | ✅ | upstream script 判据 PASS。 |
| vrs baseline | ✅ | skip-90 RMS 0.048、fixed 3575/3580、fix delta -0.11%。 |
| l1cl5 | 🟡 | skip-90 一致性 PASS，残余稳态/收敛瞬态未闭合。 |
| sf | 🔴 | 17.8 m 垂直系统差，独立机理未定。 |
| f9p | 🟡 | 水平 cm 级，垂直约 +25 cm 深水。 |
| bnx | 🟡 | 端到端可跑，binex/rinex 双链互差未闭合。 |
| 2ch / l6mrg_1file post | ✅ | 2ch full-hour官方/absolute gates PASS；l6mrg_1file official compare PASS且merge-diff sensitivity PASS，均非byte-equal；`maxobsloss`已按upstream strict `>`/default300s接线，`regularly` production reset已有full-hour post oracle。 |
| 2023 / ma10p | 🔴 | 数据/采集或 harness 未完成。 |

## 当前主要测试语义缺口

1. **utest assertion-level parity 未证明**：很多 `golden_*_utest.rs` 是合并 lane、切片、fixture contract 或内部 regression，不是 upstream `utestN` 的逐断言移植。
2. **silent pass**：主要外部IGS数据依赖 lanes 已改为显式`#[ignore]`；仍须审计其他数据路径条件return是否被误计为pass。
3. **lint 盲区已闭合但治理口径需在案**：`cargo clippy --workspace --all-targets -- -D warnings` 当前为零警告；为保留 upstream oracle 字面值、显式位流索引、upstream-shaped API 和测试 fixture 结构，workspace lint 配置集中允许若干风格类 lint，少数特殊 fixture 另有局部 `allow`。这些 allow 是工程治理记录，不是 upstream 行为豁免。
4. **wall-clock 与 deterministic oracle 不可混用**：realtime replay 的 correction-age/arrival 差可能来自宿主负载和字节到达竞赛；同宿主 upstream replay oracle 是必要对照。
5. **生成侧缺失导致自我验证闭环不存在**：ssr2obs/ssr2osr 不能用 Rust 生成输入再消费验证。

## upstream roll-forward（不属于 b9bf 锚）

截至 2026-12-25，upstream `origin/develop @ 3178e55d` 为 679 ctest/122 utest，相对 `b9bf8206` 新增 231 个测试、删除 0 个：

- 169 个 `sim_*`：`mrtk sim` 观测模拟器，Rust 完全缺失。
- 39 个 `consumer_*`：C 构建系统/FetchContent/LAPACK ABI/package embedding 矩阵；是否适用需显式豁免或定义 Rust 等价物。
- 8 个新 utest：`utest_t_correction`、`utest_t_peph_status`、`utest_has_bnc`、`utest_has_bnc_data`、`utest_vt`、`utest_vt_stop`、`utest_t_sim_gmf`、`utest_t_sim_rng`。
- 15 个其他 integration/selftest/trace：`check_blob_size_selftest`、`convert_trace`、`cssr2rtcm3_trace`、`dump_has_bnc_trace`、`dump_trace`、`gate_diff_selftest`、`has_bnc`、`has_bnc_write_error`、`igs_iflc_satant_no_file/no_glo/no_sat/rtk`、`post_correction_sateph_exit`、`rtkrcv_sbf_signals`、`ssr2obs_trace`。

这些新增面只在 b9bf 锚闭合后进入主矩阵；在此之前不得在覆盖率中混淆计数。
