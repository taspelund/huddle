configuration top_cfg of top is
  for rtl
    for u_core : core
      use entity work.core(rtl) generic map (W => 32);
    end for;
    for all : fifo
      use entity work.fifo(behav);
    end for;
    for g_lanes
      for u_lane : lane
        use configuration work.lane_cfg;
      end for;
    end for;
  end for;
end configuration top_cfg;
architecture a of e is
  for all : fifo use entity work.fifo(behav);
  for u1, u2 : c use entity work.c(rtl) generic map (W => 32, DEPTH => 1024, NAME => "a long name");
  signal x : bit;
begin
end architecture;
configuration c2 of e is
  use work.p.all;
  for a
    for g(0 to 3)
      for all : c
        use open;
      end for;
    end for;
  end for;
end;
