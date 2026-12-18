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
