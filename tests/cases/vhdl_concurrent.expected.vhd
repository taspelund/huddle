architecture rtl of top is
begin
  y <= a when sel = '1' else b;
  with op select res <= a + b when OP_ADD, a - b when OP_SUB, (others => '0') when others;
  u_comp : sub
    generic map (
      W => 8
    )
    port map (
      a => x,
      y => open
    );
  u_pos : sub
    port map (
      x,
      y
    );
  u_ent : entity work.fifo
    generic map (
      DEPTH => 16,
      WIDTH => 8
    )
    port map (
      clk   => clk,
      rst   => rst,
      din   => din,
      dout  => dout,
      full  => full,
      empty => empty
    );
  g_for : for i in 0 to 3 generate
    q(i) <= d(i) and en;
  end generate;
  g_if : if USE_FAST generate
    fast <= '1';
  elsif USE_SLOW generate
    fast <= '0';
  else generate
    fast <= 'Z';
  end generate g_if;
  g_case : case MODE generate
    when 0 =>
      m <= '0';
    when others =>
      m <= '1';
  end generate;
  assert WIDTH > 0 report "bad width" severity failure;
  check_parity(data, parity_ok);
end architecture rtl;
