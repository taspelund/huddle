module expressions;
  assign a = b + c - d * e / f % g;
  assign b = x ** 2;
  assign c = (p & q) | (r ^ s) ^~ t;
  assign d = x << 2 | y >> 1 | z <<< 3 | w >>> 1;
  assign e = a == b && c != d || e === f && g !== h;
  assign f = a < b || a <= b || a > b || a >= b;
  assign g = a ==? b || a !=? c;
  assign h = !a && ~b && -c && +d;
  assign i = &a | ~&b | |c | ~|d | ^e | ~^f;
  assign j = sel ? a : b;
  assign k = s1 ? a : s2 ? b : c;
  assign l = {a, b, {2{c}}, {4{1'b0}}};
  assign m = data[7:4] + data[i +: 4] + data[j -: 4] + data[idx];
  assign n = int'(x) + 8'(y) + signed'(z) + state_t'(2);
  assign o = '0;
  assign p = '1;
  assign q = 'x;
  assign r = 'z;
  assign s = 8'hFF + 8'b1010_1010 + 8'o17 + 32'd100 + 'hF + 4'sd3 + 12'hx_z;
  assign t = $clog2(DEPTH) + $bits(entry_t) + $signed(x);
  assign u = x inside {1, 2, [4:7]};
  assign v = arr.size() + q.first().data;
  assign w = pkg::CONST + obj.field[3].sub;
  assign x = {<<8{data}};
  initial begin
    r = 1.0e-3 + 2.5;
    #1ns;
    #(PERIOD / 2) clk = ~clk;
    s = "a \"quoted\" string\n";
    i++;
    --j;
    k += 2;
    m <<= 1;
    n |= mask;
    a = b ? (c ? d : e) : f;
  end
endmodule
