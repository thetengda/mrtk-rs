# upstream replay infrastructure (golden generation)

regenerate data files: `tar xzf ~/repos/mrtklib/tests/data/claslib/claslib_testdata.tar.gz -C upstream_replay`
then `cd upstream_replay && cp 0627239Q.bnx* 2019239Q.l6* clas_grid.* igs14_L5copy.atx isb.tbl l2csft.tbl work/`
run: `cd work && ~/repos/mrtklib/build/mrtk run -s -p 18951 -r 2 -o conf.toml` (~6min at x10)
golden lands in work/rtkrcv_201908271600.stat — committed copy in golden_239Q.stat
for 157U: replace stream paths with 0627157U.bnx / 2025157U_ch1.l6
