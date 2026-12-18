architecture a of e is
begin
  b2 : block (en = '1') is
    generic (
      W : natural
    );
    generic map (
      W => 8
    );
    signal s : bit;
  begin
    s <= guarded x;
    inner : block
    begin
      q <= s;
    end block inner;
  end block b2;
end;
