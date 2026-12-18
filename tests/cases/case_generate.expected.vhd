architecture a of e is
begin
  g : case M generate
    when 0 =>
      x <= a;
    when others =>
      x <= b;
  end generate;
  g2 : case MODE generate
    when fast : FAST_MODE =>
      signal t : std_logic;
    begin
      t <= a;
      y <= t;
    end fast;
    when SLOW | OTHER =>
      y <= b;
  end generate g2;
end;
