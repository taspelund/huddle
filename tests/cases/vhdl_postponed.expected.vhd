architecture a of e is
begin
  postponed assert x report "r";
  l : postponed assert y;
  postponed z <= a;
  postponed p(a, b);
end;
