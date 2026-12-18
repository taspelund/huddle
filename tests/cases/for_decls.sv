module m;
  initial begin
    for (real emul = 0.125; emul <= 8; emul = emul * 2) x = 1;
    for (int i = 0, StateEnumT t = t.first(); i < t.num(); i += 1, t = t.next()) begin
      is_defined |= (sig === t);
    end
    for (int unsigned  k = 0; k < 4; k++) y = k;
  end
endmodule
