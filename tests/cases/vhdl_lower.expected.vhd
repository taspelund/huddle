architecture rtl of ops is
begin
  a    <= b and c or d xor e nand f nor g xnor h;
  i    <= (j + k - l) * m / n mod o rem p;
  q    <= abs r + s ** 2;
  t    <= u & v & "01" & '1';
  w    <= x sll 2 or y srl 1 or z rol 3;
  eq   <= '1' when a = b and c /= d and e < f and g <= h and i > j and k >= l else '0';
  lit  <= 16#FF# + 2#1010# + 8#17# + 1_000 + 1.5e3;
  bits <= x"FF" & b"0101" & o"7";
  n2   <= not a;
  q2   <= unsigned'(x"0F") + to_unsigned(3, 8);
  rng  <= v'length + v'high + v'low + v'left;
  edge <= clk'event and clk = '1';
  agg  <= (others => '0');
  agg2 <= (0 => '1', 3 downto 1 => '0', others => 'Z');
  rec  <= (a => 1, b => '0');
  t1   <= now + 10 ns;
  m2   <= a ?= b;
  c2   <= ??cond;
end architecture;
