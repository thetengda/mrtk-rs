# TASKS — 当前快照（2026-12-27 更新）

本文件是当前执行队列，不再把历史战役日志、已完成中间态和未完成事项串在同一行。详细证据链在 `ledger.md`；测试面基线在 `COVERAGE.md`。

## 基线纪律

- 当前兼容性锚：MRTKLIB `develop @ b9bf8206`，即 upstream **448 个 ctest / 114 个 utest** 的矩阵。
- `main @ 62f07aa` 的 391/79 矩阵不是本项目锚；它只解释 2026-12-24 之前部分审计数字的来源。
- upstream `develop` 已继续前进到 `3178e55d`（679/122）。这些新增量属于后续 roll-forward，不回溯改写 b9bf 锚，也不能假装已经覆盖。
- `cargo test --workspace` 绿不等于 upstream matrix 绿。2026-12-29 本机复核默认结果是 **936 pass / 0 fail / 51 ignored**；被 ignored 的正是多数 full-hour realtime/behavioral-gate 车道。row-level upstream matrix 见 `docs/upstream-matrix/`。
- 任何 PASS 声明都必须带 upstream commit、输入、命令、host、deterministic/wall-clock 属性和 oracle 位置；否则只能叫 local regression。
- 进程环境变量不得静默改变求解/改正行为。2026-12-28 全量登记见 `docs/env-gates.md`：97 个唯一变量，其中 23 个是 behavior/config-gap；清理前任何 parity 证据必须先确认这些变量未设置。

## 当前已确认状态

### 基线工程状态

- 当前 master 工作线：fmt 与 CI 形状 clippy/test 绿；具体提交哈希以 git 历史为准，不在本文手工维护。
- `cargo clippy --workspace --all-targets -- -D warnings` 已清零；测试/oracle fixture 的局部 lint allow 已在 COVERAGE/ledger 登记。CI 已运行同一 `--all-targets` 形状。
- `utest_t_sigplan`已升assertion-level：卫星感知plan lookup、resolver、entry accessors、default/clas reader invariant均按b9bf逐断言复现；Obs code/SNR表示差异已在ledger立案。
- 主要外部 IGS 数据 golden 已显式 `#[ignore]`；仍须审计其他条件 return 是否误计为 pass。


### 2026-12-27 application-surface状态

- `mrtk l6extract`已不再是空白：SBF/UBX/DGS/QGC L6 extraction、SBF HAS、SBF/QGC PPP-B2b、filters/GEO list与QGC mixed-stream NAV-TIME tagging均有b9bf oracle或upstream checker证据。`mrtk convert` receiver-native input面已大幅落地：upstream `check_ubx_x20.py`与`check_qgc_tools.py`均对Rust binary直接PASS；X20/GMSD7/QGC/SBF lanes byte-equal，full-corpus UBX 237 epochs obs/nav bodies 190785/12276 bytes exact、Javad 130 epochs obs/nav bodies 604370/24914 bytes exact，Hemis/STQ/RT17 small lanes与NVS nav-only lane exact，RTCM2 deterministic `-tr` lane 186 epochs obs body84926/84926 bytes exact；fresh upstream corpus对照另显示OEM3/OEM4/SS2/Hemis-full全文件exact（仅DATE归一化）。仍未闭合RINEX2 writer/separate nav、station events与完整convbin option matrix（`-halfc`已由UBX oracle闭合）；RTCM2 type1/9/16 correction/special-message lanes仍未实现；type17 ephemeris已由synthetic upstream oracle闭合，RINEX3 obs/nav/mixed-nav-input与RINEX2 obs/typed-GLO nav-input已有byte-level oracle（mixed 437 records order/content exact，typed-GLO 912 records exact，windowed nav 29/437 records exact，`-y/-x/-tt` RINEX lanes byte-equal，RTCM3/UBX `-ts/-te` event-window lanes byte-equal，RTCM3 wildcard multi-input overlap handover lane byte-equal，`-mask/-nomask` positive/negative lanes与`-f 1/-f 2` frequency-count lanes、`-halfc` UBX lane与`-oi/-ot/-ol` nav header lanes、RINEX wildcard handover、output naming/reppath lanes与`.sbs` SBAS message log lane（474条byte-equal）byte-equal），23/24/31/32/34/36/37/59在upstream本身仍是stub-through surface；详指标在`ledger.md`最新条目与外部448-test matrix。

### 12-25 已结案或降级的深水项

- **B2B positioning consumption**：原归类错误；真因不是定位消费/C33排除，而是IFLC `$SAT` pair-code bookkeeping未按upstream记录第二频率。修复后b2b296 release lane official+sat_usage gates PASS、`C1 2I+6I` diff +0.000、upstream replay `(Q,ns)` mismatches 0/3451。
- **empty_epoch lane RAIM/valsol numeric**：真因是SPP seed完全未消费upstream SNR mask；G28 L2 C/N0 29低于高仰角30门限。修复config parse/SPP slot-aware snrmask后完整798行NMEA与upstream oracle byte-equal，不再是深水项。

- **realtime MADOCA GLONASS 零使用**：根因为 SBF GLORawCA(4026) raw-string 星历解码缺失；已移植，rt lane R coverage 0.929、十个 sat_usage keys 全 PASS。
- **l6gap 83s 收敛主体**：同因 GLONASS 星历缺失；后续 realtime ERP 与 failed-measurement epilogue fidelity 修复已把 first_fix 从 14.0s 收敛到 5.0s。fresh merge/nomerge 双车道均为 first_fix 5.0s、fix_rate 0.9838、max_herr 0.052、max_gap 2.0，与 upstream oracle 完全一致；质量序列零差异，残余仅为 realtime 非稳定 byte oracle 下的毫米/末位数值差。
- **rt lane realtime PPP-AR 主缺口**：根因为rtksvr未把ANTEX satellite PCV装入PPP引擎；修复并校正readant/start ordering后official gates PASS（rms3d 0.0324、fix82.50% vs ref83.72%、delta-1.21%）、first Q1与upstream replay同为11:11:19、positional-Q mismatches 0/3637。残余仅按其他车道的wall-clock/scheduler边界跟踪，不再单列rt fix-rate深水。
- **realtime correction-input scheduling boundary**：systematic one-epoch offset 已被相反方向 age mismatch、源码逐段对照与 fresh sf1gap 证据否定；upstream 官方测试方法明确 wall-clock replay 受 host load 影响、只能 gate behavior 而非逐历元一致。结论降级为 upstream-intrinsic wall-clock/throughput quantization boundary，不再作为 Rust 缺陷深水项；实时车道继续使用 official behavioral gates，引擎 parity 依赖 deterministic post/aligned replay。
- **realtime PPP-RTK 厘米/启动残留**：三项 upstream fidelity 缺陷已定罪修复——rtkrcv 从不加载 `file-eopfile`（原 Rust 错把 ERP 加进潮汐位移，造成 sf1gap 约 23 mm east / 13 mm up 常值偏差）、generic SSR orbit/clock validity/value 必须按 signal transmission epoch 评估、corrections-ready 但 residual formation 失败时必须先写 pre-reset filter solution 再按 upstream reset states。fresh sf1gap full-hour common epochs 3594/3594、quality mismatch 0，关键 160213–160218 recovery 六历元全部 byte-equal；合并 l6gap 双车道行为指标与 upstream 完全一致。剩余 realtime byte differences 仍按 wall-clock/non-stable-oracle 边界登记，不再列为已定罪厘米级 Rust 缺陷。
- **RTK measurement variance lane**：upstream `varerr`的per-constellation EFACT、err[5]/err[6] C/N0项、IFLC 3² amplification与ddres rover/base C/N0+LLI_HALFC +0.01接线已闭合；upstream direct-include probe exact values通过。ddres upstream six-group ordering/`ssat.sys` pairing mechanism已闭合。`ddres` phase outlier `rejc`计数、fresh-bias exact-P gate与ARMODE_INST每历元reset/bypass slip-lock语义、GF single-difference phase-jump detector、observation-code-change/Doppler detector，以及relpos epoch-end unconditional `ssat` epilogue（all-input `pt/ph` memory、paired-rover `snr`、all-satellite low-slip-bit `slipc`，含unpaired/unsupported-lane observations与post-udbias `SOLQ_NONE`路径）已按upstream闭合，udbias reset/slip输入不再缺失。relpos SPP-seeded `ssat.azel`/zdres ordering、dynamics velocity seed与epoch-start `ssat.sys`初始化已闭合；残余是SPP失败后的dynamics continuation、`SppObs`三slot及以上pseudorange geometry fallback、GLO/GAL/BDS/IRN broad-engine support与IFLC布局。
- **post-twin MADOCA SSR PPP-AR deterministic oracle**：当前`PppOptions` surface完整映射与SSR PCV/antenna wiring后，full-hour post lane 3646/3646 rows、Q序列逐历元一致（Q1 2550/Q6 1096）、skip-600 3D RMS 0.001632 m；仍非byte-equal，毫米级递推残余在案。

### 当前最高价值深水区

1. **HAS/PVS deterministic post `.stat` 与 full strict 残余**：zero-row `.has/.sbs` correction-input缺口已闭合；reduced oracle在本机strict（PVS含`.stat`；CI已暴露并登记末位host-sensitive fallback），full-hour official semantic checker均PASS且位置残余最多约0.15mm。剩余是`.stat`末位差、full strict/persistent artifact与PVS官方BRD辅助输入；realtime wall-clock scheduler boundary已另行降级为upstream-intrinsic非稳定oracle。不要再引用旧的0.137m tail作为当前复现缺陷。
2. **legacy PPP-RTK 深水**：sf 单频、f9p与l1cl5主定位链均已翻转闭合（sf full-hour official/absolute PASS且有59历元oracle；f9p full-15min official/absolute PASS且有100历元startup byte-equal oracle；l1cl5已修复漏加第一频率SSR code bias，fresh upstream direct 3598/3600 GGA byte-equal且official/absolute PASS，71历元J03 `.stat` persistent oracle strict）；剩余是l1cl5 `.stat`首历元azel语义/compensatedisp末位、官方ERP完整输入边界与2019/239官方bnx lane审计。l1cl5 converted-RINEX companion chain已有61历元upstream NMEA oracle strict byte-equal；upstream自身direct-BINEX/RINEX相差RMS1.270cm/max3.921cm，因此该互差重分类为上游输入表示差异而非Rust缺陷。彼此独立，不要用“收敛深度已决胜”笼统覆盖。
3. **`.stat`/output management 精确面**：postpos/CLI `-y` PPP `.pos.stat` state output已接入并有IGS IFLC gal/glo level1/level2 upstream oracle；SPP/conventional RTK `.pos.stat`均已接入；RINEX3 SPP level2 oracle 1110/1110行byte-equal，RTK level2 oracle 1860行中1859行strict byte-equal（唯一残余为00:39:30 float-state z坐标0.1mm末位差）；rnx2rtkp output-format flags已有XYZ/DMS/UTC/NMEA/ENU oracle（RTK ENU regression gate只normalize decimal末位，solver numerics不由该lane背书）；geoid-height与outvel formatting已闭合，SPP Doppler velocity values已在开发主机通过upstream float `obsd_t::D` quantization闭合到byte-equal（CI velocity suffix有记录的跨glibc平台容差）。`post_sys_override`的repeated`-sys` union已修，MALIB `$SAT` systems surface已复现upstream要求的`GJ`。PPP dynamics `$VELACC`、MALIB SPP `.pos` NMEA 21个历元longitude末位/校验和残余与单行`$SAT` 0.1mm末位、RTK/PPP velocity covariance、`outopt`/SOLF_STAT/GSIF、extended NMEA、conventional-RTK optional `$ION/$TROP/$HWBIAS` state rows、低高度backward `slipc`计数偏差与残余末位差仍未闭合。upstream datum仅为header label，不存在缺失的datum conversion。

## 队列（价值序）

1. **测试治理残余**——all-target lint 盲区已闭合；剩余是 env-gate 行为测试登记。文档/注释/448/114 基线校正已在 task102 完成。
2. **raw receiver 剩余 fidelity**——task103/104 已完成 NovAtel canonical `CODE_L*`、signal-plan slots、RANGECMPB 与完整 OEM3 dispatch oracle parity、SBF/BINEX placeholder 清理；OEM4 dispatch surface 已覆盖；剩余是其他 receiver protocol depth；shared raw-length/lock-state ABI、UBX upstream dispatch surface（10 message ids）已覆盖，RXM-RAW/RAWX/SFRB/NAV-time/TRK measurement lanes 与 RXM/TRK-SFRBX multi-GNSS navigation lanes 均有 oracle；Crescent upstream switch surface（bin1/65/66/76/80/94/95/96）、SS2完整 corpus lane、NVS/SkyTraq/RT17 upstream lanes已覆盖且有 oracle；JAVAD navigation/time lane与 measurement families已有真实 full-corpus oracle；下一步是 剩余 receiver/dedicated-format depth 与 shared raw ABI（SBF upstream switch、BINEX record0x01 switch、RT17 semantic lanes与UBX`input_raw` dispatch已闭合；剩余完整station object（marker/ISB等）、raw-station metadata consumption、classical/IGS-SSR end-to-end positioning parity与receiver option parity；rtksvr shared-Raw迁移和type1041 NavIC星历已收口；final shared-Obsd/RINEX Doppler float quantization audit面已闭合；RINEX2/3 SNR uint16 0.001dBHz quantum与低两位LLI bits已按upstream闭合；raw/RTCM final shared-Obsd SNR conversion已统一复现uint16 low-bit edge；RINEX2 dynamic collision/static extended assignment与RINEX2 shift lane已闭合，LLI逐协议semantic审计仍残余）。
3. **RINEX writer/`mrtk convert` 完整矩阵**——现实使用面已基本闭合：RINEX2/2.12 writer、`-ro/-span/-mask/-nomask/-f/-halfc/-oi/-ot/-ol/-y/-x/-tt`、multi-input handover、TIMETAG/mtime inference、RINEX2 ION/DELTA-UTC input、`.sbs` log与output naming/reppath均有byte-level upstream oracle；typed RINEX2 H/L/J已定罪为upstream自身空输出的behavioral parity。剩余仅station-list transitions/events（需多站/event流）与QGC first-NAV-TIME file scan等niche边界；不再把它当作主阻塞项。
4. **rtksvr/stream 剩余广度**——TCP console 功能面、网络 stream 类型、output management、NMEA-GSA/GSV、SOLF_STAT、RTK-mode state records、剩余 rtkrcv integration matrix 广度。现有 full-hour lanes 多已被 ignored，不能把存在当作默认验证。
5. **ssr2obs/ssr2osr 生成侧**——`ssr2obs` RINEX3 baseline、2025 QZSS L1C/A/L1C+L5、single-G15 correction boundary、RTCM3 `-b` MSM4 binary与reduced self-generated VRS→post闭环已由strict oracle/persistent regression验证；2025 L1C+L5 downstream已固化为原始BINEX rover/upstream-input-shape reduced persistent strict regression（47历元、94/94 NMEA行byte-equal，并保留frequency/absolute gates）；manual full-hour downstream在同upstream-generated reference下7172/7172 NMEA行byte-equal（`.stat` 205512/205602行byte-equal，残余90行）；`ssr2osr` mode10 NMEA与`.stat` reduced oracle均已strict byte-equal，manual full-hour `.stat`仅剩1个`$SAT`末位差异；mode11 reduced oracle strict且manual full-hour NMEA/`.stat`均byte-equal；`ssr2osr` stdout surface已由persistent reduced oracle闭合；后续优先补full-hour persistent strict regression，并攻`ssr2obs` full-hour残余8个载波末位差异与full-hour RTCM3 persistent oracle。
6. **改正服务 positioning consumption 收口**——B2B IFLC `$SAT` bookkeeping、MADOCA L6E SSR post positioning oracle、IGS precise-products PPP SNR-mask deterministic oracle、IGS IFLC高slot L5 fallback oracle、IGS-RTS RTCM-SSR post oracle及time-keyed correction-file reopen/swap oracle、HAS `.has`与SouthPAN PVS `.sbs` deterministic post input/consumption均已闭合；剩余重点是`.stat`末位/full strict persistent oracle、PVS官方BRD输入链、correction-vintage边界和其他服务的end-to-end behavioral oracle。
7. **RTK 广度**——mode12 solver核心语义已对齐（constellation covariance、VRS lock/vsat/restamb、epoch sync、VRS variance/udbias/udion、NFREQ3默认frequency pair与multi-level PAR）；committed 120-epoch regression oracle已闭合到GGA 120/120 byte-equal、`.stat`5033/5040 byte-lines（`$SAT`4680/4680、`$CLK`120/120、`$POS`118/120、`$VELACC`115/120），full untrimmed reference-stream lane已固化为ignored external-data regression oracle，fresh b9bf指标q/ns/age/refid581/581 exact、GGA至少580/581 byte-equal、`.stat`至少24389/24402 byte-lines equal，残余仅末位solver numerics；剩余multi-channel reference/facility `set_init_pb`、multi-channel intpres memory、完整NFREQ5架构（dynamic measurement width与posopt frequency-pair variants已闭合；VRS L1-L5 GF-slip与backward LLI字面分支已补齐，backward集成效用仍属upstream-order quirk审计）、Galileo/BDS完整频率槽、完整 trop gradient、RTK eclipse/RAIM 与 validation matrix。当前 RTK crate 不是 upstream 全系统全频面。
8. **post-processing 完整性**——RTK backward/combined/smoothing与multi-tu static-single边界已闭合；broadcast-only PPP forward/backward/combined已闭合到开发/oracle host各120/120 rows byte-equal（跨host CI仅严格非数值字段+毫米级数值fallback）；剩余完整sta_t/raw-station metadata、precise-products PPP/PPP-AR soltype数值oracle（forward est-stec/est-ztdgrad、official combined dual-freq/est-ztdgrad与IGS PPP-AR GE已闭合到solution rows byte-equal；PPP-AR GPS-only semicodeless为240/241 rows byte-equal且唯一残余是01:21高度0.1mm舍入差；receiver-OSB/unbias coverage-complete lanes均241/241 rows byte-equal；cqbias same-signal fallback与50m Galileo ISB lanes亦241/241 rows byte-equal；ti120长间隔ionosphere-rate lane 61/61 rows且q/ns一致（25行sub-mm数值残余，max0.715mm）；ts-only（-ts无-te）lane 252/252 rows byte-equal；GPS-no-L2 IFLC高slot fallback lane 241/241 rows byte-equal；IGS-RTS RTCM-SSR post lane 80/80 rows byte-equal；precise-products PPP seed shared-`sol` warm state与`vare+varc` weighting已按upstream闭合；IFLC base/gal/glo lanes均119/119 rows且q/ns一致（gal仅1行0.1mm，glo已byte-equal；base残余23行≤0.135mm、gal 1行0.1mm）；结构性残余是realtime IFLC高slot fallback端到端oracle、精确NF=1/NI=0 state-layout、Bias-SINEX动态重读/SSR/FCB优先级与trace-only全NFREQ slot准备）、mode12 VRS core dispatch/fix-and-hold/filter2/dynamic measurement-width/posopt frequency-pair/single-channel intpres与`.stat` PPP-outstat dispatch主体已接通，但multi-channel reference-facility handling、multi-channel intpres memory与完整NFREQ5 state architecture未闭合，mode9深水数值残余；post QZSS L6 `.l6/.l6d/.l6e` input recognition/classification scan、`set_clas_files`、correction scheduling/retrieval/base composition与mode9 engine consumption/dispatch已闭合，`claslib_ppp_rtk_2ch` full-hour post oracle已达到upstream行为判据；`l6mrg_1file` official/merge-sensitivity oracle与`misc-maxobsloss` reset已闭合，L2C quarter-cycle parser/consumer已接线但非零receiver端到端oracle仍缺；`regularly` production post reset已由full-hour oracle闭合（5 resets、3575 recovered，q/ns/refid/reset-position一致）；mode9 `.pos.stat` wiring/topology已闭合并通过qzs_ar_off official semantic checker；30s interval production oracle已闭合到117/119 GGA byte-equal；single-frequency `claslib_ppp_rtk_sf` full-hour official+absolute gates已PASS且有59历元self-contained reduced oracle（Q/ns/refid全一致，post-convergence RMS1.281cm/max2.286cm，仍非byte-equal）。残余为filter-state numerics与首历元G07 acceptance。
9. **upstream roll-forward 审计**——b9bf 矩阵闭合后再处理 `b9bf8206..origin/develop`：simulator、HAS-BNC、peph gap/status、最新 config validation、trace/consumer/sbf-signals 等新增面。
10. **env-probe/behavior-gate 工程债收敛**——生产源码中的环境变量实验门需要注册、分类、默认值审查，并尽量 feature-gate 或删除。

## 已结案，不再占用队列

- fix-and-hold upstream 默认语义（minfix=1）。
- selfreqpair/QZSS L5 freq3 分歧。
- vrs baseline upstream级复现（skip-90 RMS 0.048、fixed 3575/3580）；这不等于所有 VRS 变体和生成侧完成。
- A3 type5/SPP warmup fallback 已在 ppprtk harness 实现；不要再把 AUDIT 中“缺失”当当前状态。
- GLORawCA(4026) decode 与 realtime MADOCA GLONASS availability。

## 方法学资产

- upstream 直跑地面真相法：`mrtk post -k conf` 或官方 replay 直跑采收 `.pos/.stat/.trace`，测量内容分歧必须以此裁判。
- 残差指纹：频率无关+星相关=几何/时标层；频率相关=测量层；常值偏移=整数锁定/整形混沌族。
- pos 行在 OUTPOS 文件而非 stdout；判据必须读 pos/stat/oracle 文件。
- wall-clock realtime harness 与同宿主 deterministic harness 不可混用；compare host、speed、load 必须记录。

## 数据资产纪律

- `/tmp` 重启即清；输入数据放 `~/.cache/mrtk-rs-data/`，产出即收 `~/.cache/mrtk-rs-variants/` 或仓库 `tests/data` oracle。
- oracle 必须带 provenance（upstream commit、命令、host、日期、输入 hash）。
