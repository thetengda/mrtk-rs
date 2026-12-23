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

## 队列（价值序）
1. 收敛瞬态统一审查+9 状态动力学手术（规格全档——2-3 满产能窗口）
2. rtksvr/stream 子系统（~60 测试——最大剩余面）
3. ssr2obs/ssr2rtcm 生成侧移植（规格在 NFREQ3_PLAN.md）
4. madoca/has/b2b/igs 广度线（解码器在——集成 harness 未建）
5. vrs 变体矩阵——**前提侦察结案**：rtk 引擎 NFREQ=2 硬编·频率对选择系生成侧语义——深架构票
6. sf/f9p 垂直/l1cl5 稳态深水区（独立机理调查）
7. 2023/ma10p 数据采集

## 方法学资产（跨会话复用）
- upstream 直跑地面真相法（`mrtk post -k conf` 直跑采收 .nmea.stat/.trace）——测量内容分歧的决定性裁判
- 残差指纹诊断：频率无关+星相关=几何/时标层·频率相关=测量层·常值偏移=整形混沌族
- 测量纪律：pos 行在 OUTPOS 文件非 stdout——判据必须读 pos 文件
- pos2nmea/compare_nmea/compare_nmea_abs --f5 判据工具链成熟

## 数据资产纪律
- /tmp 重启即清——输入数据 ~/.cache/mrtk-rs-data/ 持久——产出即收 ~/.cache/mrtk-rs-variants/
- conv157.l6=ch1 拷贝——157U harness 输入齐
